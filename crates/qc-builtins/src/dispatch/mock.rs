// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/pr_cmds.c, PF_tracearea, PF_movestep

//! [`MockBuiltins`]: the builtins with no map and no clock behind them.
//!
//! Some builtins need the map, such as `traceline`, and one needs the time of day. Here
//! they get fixed answers, the same on every run: the map is empty space with a floor under each
//! entity (DIFF-7), and it is always 1970-01-01 (BUILTIN-18.7). [`BaseBuiltins`] answers every
//! other builtin, as it does in the game.
//!
//! The game's server answers the ones that need the map itself, with one exception: vkQuake's
//! `strftime` has no real answer yet, so a server under vkQuake's rules refuses it.

use super::*;
use crate::STRINGTEMP_LENGTH;
use crate::dispatch::engine_vars::checked_self;
use crate::dispatch::engine_vars::read_field_float;
use crate::dispatch::engine_vars::read_field_vector;
use crate::dispatch::engine_vars::read_system_vector;
use crate::dispatch::engine_vars::write_field_float;
use crate::dispatch::engine_vars::write_field_int;
use crate::dispatch::engine_vars::write_field_vector;
use crate::dispatch::engine_vars::write_system_global;
use crate::dispatch::engine_vars::write_system_global_float;
use crate::dispatch::engine_vars::write_system_vector;
use crate::dispatch::parms::PARM1;
use crate::dispatch::parms::PARM2;
use crate::dispatch::parms::PARM3;
use crate::dispatch::parms::PARM4;
use crate::dispatch::parms::PARM5;
use crate::dispatch::parms::invalid_entity;
use crate::dispatch::parms::read_parm_edict;
use crate::dispatch::parms::read_parm_float;
use crate::dispatch::parms::read_parm_vector;
use crate::dispatch::parms::write_parm_vector;
use crate::dispatch::parms::write_return_edict;
use crate::dispatch::parms::write_return_float;
use crate::dispatch::parms::write_return_int;
use crate::dispatch::parms::write_return_string;
use crate::moment::Moment;

/// `movetogoal` steps when `self` is turned from `ideal_yaw` by at most this many degrees, or by at
/// least [`FACING_ABOVE`] (DIFF-7.8).
const FACING_BELOW: f32 = 45.0;
/// The other side of the turn from [`FACING_BELOW`].
const FACING_ABOVE: f32 = 315.0;

/// The builtins as a program run on its own calls them: in a test, in the comparison with id's
/// VM, or by the IDE's `vm.run`. The game never uses this type.
#[derive(Clone, Debug, Default)]
pub struct MockBuiltins {
    base: BaseBuiltins,
    /// Each line the VM warned with since they were last taken, without its line feed
    /// (FTEVM-17.2).
    warnings: Vec<String>,
}

impl MockBuiltins {
    /// The builtins over the engine state `engine`.
    #[must_use]
    pub const fn with_engine(engine: EngineState) -> Self {
        Self {
            base: BaseBuiltins::with_engine(engine),
            warnings: Vec::new(),
        }
    }

    /// The lines the VM warned with since the last call, in order (FTEVM-17.2).
    pub fn take_warnings(&mut self) -> Vec<String> {
        core::mem::take(&mut self.warnings)
    }

    /// The engine state, for reading what a builtin wrote.
    #[must_use]
    pub const fn engine(&self) -> &EngineState {
        self.base.engine()
    }

    /// The engine state, for a test to set up.
    pub const fn engine_mut(&mut self) -> &mut EngineState {
        self.base.engine_mut()
    }

    /// The mocked builtin `number`, or `None` when [`BaseBuiltins`] answers it.
    fn mocked(
        &mut self,
        number: u32,
        context: &mut Context<'_, '_>,
    ) -> Option<Result<(), BuiltinError>> {
        let own = match BuiltinSet::from(self.base.engine.profile) {
            BuiltinSet::VkQuake => match number {
                90 => Some(Self::b_tracebox(context)),
                478 => Some(self.b_strftime(context)),
                _ => None,
            },
            BuiltinSet::Hexen2 => match number {
                33 => Some(h2_tracearea(context)),
                82 => Some(h2_movestep(context)),
                _ => None,
            },
            BuiltinSet::Id | BuiltinSet::QuakeWorld => None,
        };
        if own.is_some() {
            return own;
        }
        // The numbers all three games share.
        Some(match number {
            16 => Self::b_traceline(context),
            17 => self.b_checkclient(context),
            32 => self.b_walkmove(context),
            34 => self.b_droptofloor(context),
            40 => Self::b_checkbottom(context),
            41 => Self::b_pointcontents(context),
            44 => Self::b_aim(context),
            67 => self.b_movetogoal(context),
            _ => return None,
        })
    }

    /// `strftime(uselocaltime, format, ...)`, vkQuake's `PF_strftime` at the mock's instant
    /// (BUILTIN-18.7): a new engine string holding `format` written out.
    fn b_strftime(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let format = self.base.engine.read_parm_string(context, PARM1)?;
        let written = Moment::default().strftime(&format, STRINGTEMP_LENGTH);
        let value = self.base.engine.strings.make(written);
        write_return_string(context, value)
    }

    /// `tracebox(v1, mins, maxs, v2, nomonsters, ent)`, vkQuake's `PF_tracebox`
    /// (BUILTIN-18.42): a start or end holding a NaN is set to 0 0 0 in its parameter, then the
    /// mock's trace, which hits nothing (DIFF-7.1).
    fn b_tracebox(context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let mut ends = [
            read_parm_vector(context, PARM0)?,
            read_parm_vector(context, PARM3)?,
        ];
        let _mins = read_parm_vector(context, PARM1)?;
        let _maxs = read_parm_vector(context, PARM2)?;
        let _nomonsters = read_parm_float(context, PARM4)?;
        let _ent = read_parm_edict(context, PARM5)?;
        for (end, parm) in ends.iter_mut().zip([PARM0, PARM3]) {
            if end.iter().any(|c| c.is_nan()) {
                *end = [0.0; qc_types::PROGS_VECTOR_SLOTS];
                write_parm_vector(context, parm, *end)?;
            }
        }
        let [_v1, v2] = ends;
        write_empty_trace(context, v2)
    }

    /// `traceline(v1, v2, nomonsters, forent)` (DIFF-7.1): hits nothing; writes the nine trace
    /// globals with `trace_endpos` a copy of PARM1.
    fn b_traceline(context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let _v1 = read_parm_vector(context, PARM0)?;
        let v2 = read_parm_vector(context, PARM1)?;
        let _nomonsters = read_parm_float(context, PARM2)?;
        // forent is read with the G_EDICT check (BUILTIN-2.9), though the mock ignores it.
        let _forent = read_parm_edict(context, PARM3)?;
        write_empty_trace(context, v2)
    }

    /// `pointcontents(v)` (DIFF-7.2): returns -1 (`CONTENTS_EMPTY`).
    fn b_pointcontents(context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let _v = read_parm_vector(context, PARM0)?;
        write_return_float(context, -1.0)
    }

    /// `checkbottom(e)` (DIFF-7.4): returns 1.
    fn b_checkbottom(context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let _e = read_parm_edictnum(context, PARM0)?;
        write_return_float(context, 1.0)
    }

    /// `aim(e, speed)` (DIFF-7.4): returns a copy of `v_forward`.
    fn b_aim(context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let _e = read_parm_edictnum(context, PARM0)?;
        let _speed = read_parm_float(context, PARM1)?;
        let v_forward = read_system_vector(context, SysGlobal::VForward)?;
        write_return_vector(context, v_forward)
    }

    /// `checkclient()` (DIFF-7.3): chooses the next qualifying client, with no PVS; does not
    /// read `self`.
    fn b_checkclient(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let maxclients = context.machine().edicts().maxclients();
        let clock = self.base.engine.clock;
        // DIFF-7.3: reconsider when at least 0.1 seconds have passed since the last choice.
        if clock - self.base.engine.checkclient.last_check_time >= BUILTIN_CHECKCLIENT_INTERVAL {
            let chosen = self.pick_client(context, maxclients)?;
            self.base.engine.checkclient.last_check = chosen;
            self.base.engine.checkclient.last_check_time = clock;
        }
        let chosen = self.base.engine.checkclient.last_check;
        // DIFF-7.3: the world when the chosen edict is free or its health is 0 or less.
        let chosen_number = EdictNumber::from_i32(chosen).unwrap_or(EdictNumber::WORLD);
        let free = context
            .machine()
            .edicts()
            .is_free(chosen_number)
            .unwrap_or(true);
        let health = read_field_float(context, chosen_number, SysField::Health).unwrap_or(0.0);
        if free || health <= 0.0 {
            return write_return_edict(context, 0);
        }
        write_return_edict(context, chosen)
    }

    /// DIFF-7.3's choice: from `check + 1` (clamped), wrapping, the first client that is not
    /// free, has health above 0 and no `FL_NOTARGET`; `check` when none qualifies.
    fn pick_client(
        &self,
        context: &mut Context<'_, '_>,
        maxclients: usize,
    ) -> Result<i32, BuiltinError> {
        if maxclients == 0 {
            return Ok(0);
        }
        let max_i32 = i32::try_from(maxclients).unwrap_or(1);
        // check: the last choice clamped to 1 to maxclients.
        let check = self.base.engine.checkclient.last_check.clamp(1, max_i32);
        let mut n = check;
        for _ in 0..maxclients {
            n = if n == max_i32 { 1 } else { n.saturating_add(1) };
            let number = EdictNumber::from_i32(n).unwrap_or(EdictNumber::WORLD);
            let free = context.machine().edicts().is_free(number).unwrap_or(true);
            if free {
                continue;
            }
            let health = read_field_float(context, number, SysField::Health).unwrap_or(0.0);
            let flags =
                float_to_int(read_field_float(context, number, SysField::Flags).unwrap_or(0.0));
            if health > 0.0 && flags & BUILTIN_FL_NOTARGET == 0 {
                return Ok(n);
            }
        }
        Ok(check)
    }

    /// `droptofloor()` (DIFF-7.5): leaves origin, links `self`, sets `FL_ONGROUND`, sets
    /// `groundentity` to the world, returns 1.
    fn b_droptofloor(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let self_num = checked_self(context)?;
        self.base.link_edict(context, self_num)?;
        let flags = float_to_int(read_field_float(context, self_num, SysField::Flags)?);
        let new_flags = int_to_float(flags | BUILTIN_FL_ONGROUND);
        write_field_float(context, self_num, SysField::Flags, new_flags)?;
        write_field_int(context, self_num, SysField::Groundentity, 0)?;
        write_return_float(context, 1.0)
    }

    /// `walkmove(yaw, dist)` (DIFF-7.6, DIFF-7.7).
    fn b_walkmove(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let yaw = read_parm_float(context, PARM0)?;
        let dist = read_parm_float(context, PARM1)?;
        let self_num = checked_self(context)?;
        if !can_move(context, self_num)? {
            return write_return_float(context, 0.0);
        }
        Self::step_self(context, self_num, yaw, dist)?;
        self.base.link_edict(context, self_num)?;
        write_return_float(context, 1.0)
    }

    /// `movetogoal(step)` (DIFF-7.8): turns `self` as `ChangeYaw`, steps when within 45 degrees
    /// of `ideal_yaw`, links; writes 0 to RETURN only when `self` cannot move.
    fn b_movetogoal(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let step = read_parm_float(context, PARM0)?;
        let self_num = checked_self(context)?;
        if !can_move(context, self_num)? {
            return write_return_float(context, 0.0);
        }
        self.base.change_yaw(context, self_num)?;
        let yaw = read_field_float(context, self_num, SysField::IdealYaw)?;
        let angles_y = read_field_vector(context, self_num, SysField::Angles)?[1];
        // DIFF-7.8: step only when angles_y - ideal_yaw is not strictly between 45 and 315.
        let delta = angles_y - yaw;
        if !(delta > FACING_BELOW && delta < FACING_ABOVE) {
            Self::step_self(context, self_num, yaw, step)?;
        }
        self.base.link_edict(context, self_num)
        // DIFF-7.8: writes nothing to RETURN.
    }

    /// The step of DIFF-7.6 along yaw `a` by distance `d`, writing `origin_x` and `origin_y`.
    ///
    /// id's `PF_walkmove`/`movetogoal` keeps the yaw in a `float` (`yaw = yaw*M_PI*2 / 360`),
    /// so the double product is rounded to f32 before `cos`/`sin` (DIFF-7.6). `double_to_float`
    /// does that `(f32)(...)` round; the promotion back to double for the library call is exact.
    fn step_self(
        context: &mut Context<'_, '_>,
        number: EdictNumber,
        a: f32,
        d: f32,
    ) -> Result<(), BuiltinError> {
        let y = f64::from(double_to_float(
            f64::from(a) * core::f64::consts::PI * 2.0 / math::DEGREES_PER_TURN,
        ));
        let move_x = double_to_float(y.cos() * f64::from(d));
        let move_y = double_to_float(y.sin() * f64::from(d));
        let origin = read_field_vector(context, number, SysField::Origin)?;
        let new = [origin[0] + move_x, origin[1] + move_y, origin[2]];
        write_field_vector(context, number, SysField::Origin, new)
    }
}

impl FteHost for MockBuiltins {
    fn base(&mut self) -> &mut BaseBuiltins {
        &mut self.base
    }
}

impl Builtins for MockBuiltins {
    fn call(&mut self, number: u32, context: &mut Context<'_, '_>) -> Result<(), RunError> {
        // No host takes what the builtins print.
        self.base.engine.console.clear();
        let Some(number) = self.answer_fte(number, context)? else {
            return Ok(());
        };
        match self.mocked(number, context) {
            Some(result) => result.map_err(|error| to_run_error(context, error)),
            None => self.base.call(number, context),
        }
    }

    fn run_ended(&mut self, machine: &Machine) {
        self.base.run_ended(machine);
    }

    fn limit(&self) -> Option<u32> {
        self.base.limit()
    }

    fn engine_string(&self, value: i32) -> Option<&[u8]> {
        self.base.engine_string(value)
    }

    fn watched(&mut self, machine: &mut Machine, progs: &Progs<'_>, change: &WatchChange) {
        self.base.watched(machine, progs, change);
    }

    fn rand(&mut self) -> Option<u32> {
        self.base.rand()
    }

    fn engine_buffer(&mut self, value: i32) -> Option<&mut Vec<u8>> {
        self.base.engine_buffer(value)
    }

    fn warn(&mut self, message: &str) {
        self.warnings
            .push(message.trim_end_matches('\n').to_owned());
    }
}

/// Whether edict `number` is on the ground, flying or swimming, the monsters that may move
/// (DIFF-7.6, DIFF-7.8).
fn can_move(context: &mut Context<'_, '_>, number: EdictNumber) -> Result<bool, BuiltinError> {
    let flags = float_to_int(read_field_float(context, number, SysField::Flags)?);
    Ok([BUILTIN_FL_ONGROUND, BUILTIN_FL_FLY, BUILTIN_FL_SWIM]
        .iter()
        .any(|flag| flags & flag != 0))
}

/// The trace globals of a trace through the mock's empty world to `end` (DIFF-7.1): nothing
/// hit, the whole way, in the open.
fn write_empty_trace(context: &mut Context<'_, '_>, end: [f32; 3]) -> Result<(), BuiltinError> {
    write_system_global_float(context, SysGlobal::TraceAllsolid, 0.0)?;
    write_system_global_float(context, SysGlobal::TraceStartsolid, 0.0)?;
    write_system_global_float(context, SysGlobal::TraceFraction, 1.0)?;
    write_system_vector(context, SysGlobal::TraceEndpos, end)?;
    write_system_vector(context, SysGlobal::TracePlaneNormal, [0.0, 0.0, 0.0])?;
    write_system_global_float(context, SysGlobal::TracePlaneDist, 0.0)?;
    let world = context
        .machine()
        .edicts()
        .edict_num(0)
        .map_err(|_| invalid_entity())?;
    write_system_global(context, SysGlobal::TraceEnt, Slot::from(world))?;
    write_system_global_float(context, SysGlobal::TraceInopen, 1.0)?;
    write_system_global_float(context, SysGlobal::TraceInwater, 0.0)
}

/// `tracearea(v1, v2, mins, maxs, nomonsters, forent)`, `PF_tracearea` (H2-4.28): the mock's
/// empty-world trace (DIFF-7.1) after every argument is read, `forent` by `G_EDICT`.
fn h2_tracearea(context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
    let _v1 = read_parm_vector(context, PARM0)?;
    let v2 = read_parm_vector(context, PARM1)?;
    let _mins = read_parm_vector(context, PARM2)?;
    let _maxs = read_parm_vector(context, PARM3)?;
    let _nomonsters = read_parm_float(context, PARM4)?;
    let _forent = read_parm_edict(context, PARM5)?;
    write_empty_trace(context, v2)
}

/// `movestep(x, y, z, set_trace)`, `PF_movestep` (H2-4.29): as the mock's `walkmove` judges
/// (DIFF-7.7), `self` moved by the whole vector and not linked; the int 1 or 0.
fn h2_movestep(context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
    let self_num = checked_self(context)?;
    let step = [PARM0, PARM1, PARM2].map(|n| read_parm_float(context, n));
    let [x, y, z] = step;
    let step = [x?, y?, z?];
    let _set_trace = read_parm_float(context, PARM3)?;
    if !can_move(context, self_num)? {
        return write_return_int(context, 0);
    }
    let origin = read_field_vector(context, self_num, SysField::Origin)?;
    let moved = [0, 1, 2].map(|i| {
        let pick = |v: [f32; 3]| v.get(i).copied().unwrap_or(0.0);
        pick(origin) + pick(step)
    });
    write_field_vector(context, self_num, SysField::Origin, moved)?;
    write_return_int(context, 1)
}

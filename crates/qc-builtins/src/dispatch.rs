// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_cmds.c, pr_builtin, PF_Fixme, PF_makevectors, PF_random, PF_normalize, PF_vlen, PF_vectoyaw, PF_vectoangles, PF_ftos, PF_vtos, PF_rint, PF_floor, PF_ceil, PF_fabs, PF_traceon, PF_traceoff, PF_break
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_cmds.c, PF_Spawn, PF_Remove, PF_Find, PF_nextent, PF_findradius, PF_setspawnparms, PF_setorigin, PF_setsize, PF_setmodel, PF_precache_sound, PF_precache_model, PF_precache_file, PF_bprint, PF_sprint, PF_centerprint, PF_dprint, PF_stuffcmd, PF_localcmd, PF_changelevel, PF_cvar, PF_cvar_set, PF_sound, PF_ambientsound, PF_particle, PF_lightstyle, PF_makestatic, PF_WriteByte, PF_WriteChar, PF_WriteShort, PF_WriteLong, PF_WriteCoord, PF_WriteAngle, PF_WriteString, PF_WriteEntity, PF_error, PF_objerror, PF_coredump, PF_eprint
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/sv_main.c, SV_StartSound, SV_StartParticle
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/pr_cmds.c, pr_builtin, PF_logfrag, PF_stof, PF_setmodel, PF_setsize, PF_sound
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_send.c, SV_StartSound

//! [`MockBuiltins`]: the builtin dispatch that runs a progs over a [`qc_vm::Machine`].
//!
//! Implements the dispatch of BUILTIN-1: the VM has checked the number is at least 1 and below
//! [`qc_vm::Builtins::limit`] when there is one (VM-14.7, QW-3.1) and set the argument count
//! (VM-14.1); this reads each builtin's arguments from the parameter slots and writes its
//! result to `OFS_RETURN` or the system globals (BUILTIN-1.3, BUILTIN-1.4, PROGS-18). A number
//! with no builtin fails with the `PF_Fixme` error (BUILTIN-1.2).
//!
//! The class pure builtins (BUILTIN-4.1) need no engine; the class state, output and world
//! builtins (BUILTIN-4.2 to BUILTIN-4.4) read and write the [`MockEngine`] fixture by the
//! deterministic rules of `differential.md` (DIFF-6, DIFF-7).

use qc_edict::EdictNumber;
use qc_edict::system::{SysField, SysGlobal};
use qc_progs::{Game, QW_LIMIT_MAX_CLIENTS};
use qc_types::{EntityRef, PROGS_OFS_RETURN, Slot, ofs_parm};
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qc_vm::{Builtins, Context, ErrorKind, RunError};
use qs_bytes::atof::atof;

use crate::error::{BuiltinError, FatalError, RuntimeError};
use crate::info::{InfoTable, InfoValue};
use crate::mock::{
    BUILTIN_CHECKCLIENT_INTERVAL, BUILTIN_FL_FLY, BUILTIN_FL_NOTARGET, BUILTIN_FL_ONGROUND,
    BUILTIN_FL_SWIM, EngineProfile, LIMIT_MAX_DATAGRAM, MessageDest, MockEngine, Overflow,
    Precache, SetString, StaticBuffer, Unimplemented, VKQUAKE_MAX_DATAGRAM,
};
use crate::strbuf::{BufferSlot, Placement, StringIndex};
use crate::tokenize::MAX_SEPARATORS;
use crate::tokenize::TokenIndex;
use crate::userinfo::ClientCommand;
use crate::userinfo::ClientSlot;
use crate::{STRINGTEMP_LENGTH, STRINGTEMP_TEXT};
use crate::{cstring, printf, strconv, strftime, vkstrings};
use crate::{hexen2_math, math};

/// The builtin dispatch over a mock engine (DIFF-6, DIFF-7).
///
/// Holds the mock engine fixture the class state, output and world builtins read and write
/// (DIFF-6, DIFF-7).
#[derive(Clone, Debug)]
pub struct MockBuiltins {
    engine: MockEngine,
}

impl Default for MockBuiltins {
    fn default() -> Self {
        Self {
            engine: MockEngine::new("test", 0, 1),
        }
    }
}

impl MockBuiltins {
    /// A dispatch over the given engine fixture.
    pub const fn with_engine(engine: MockEngine) -> Self {
        Self { engine }
    }

    /// The engine fixture, for reading what a builtin wrote.
    pub const fn engine(&self) -> &MockEngine {
        &self.engine
    }

    /// The engine fixture, for a test to set up state.
    pub const fn engine_mut(&mut self) -> &mut MockEngine {
        &mut self.engine
    }

    /// Dispatches one builtin, returning a [`BuiltinError`] the caller maps to a [`RunError`].
    fn dispatch(&mut self, number: u32, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        // QW-3.2: the game decides the table; a profile only extends Quake's.
        match context.machine_view().edicts().layout().game() {
            Game::QuakeWorld => {
                return match self.quake_world_builtin(number, context) {
                    Some(result) => result,
                    None => self.shared_builtin(number, context),
                };
            }
            // H2-4.1: Hexen II's table, which keeps id's builtin where it is id's.
            Game::Hexen2 => {
                return match self.hexen2_builtin(number, context) {
                    Some(result) => result,
                    None => self.shared_builtin(number, context),
                };
            }
            Game::Quake => {}
        }
        if self.engine.profile == EngineProfile::VkQuake
            && let Some(result) = self.vkquake_extension(number, context)
        {
            return result;
        }
        self.shared_builtin(number, context)
    }

    /// The builtin `number` of the table Quake and QuakeWorld share, id's `pr_builtin`, with a
    /// gap or an unported number as `PF_Fixme` (BUILTIN-1.2).
    fn shared_builtin(
        &mut self,
        number: u32,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        match number {
            // --- class pure: math and strings (BUILTIN-6, BUILTIN-7) ---
            1 => self.b_makevectors(context),
            7 => self.b_random(context),
            9 => self.b_normalize(context),
            12 => self.b_vlen(context),
            13 => self.b_vectoyaw(context),
            51 => self.b_vectoangles(context),
            36 => self.b_rint(context),
            37 => self.b_floor(context),
            38 => self.b_ceil(context),
            43 => self.b_fabs(context),
            26 => self.b_ftos(context),
            27 => self.b_vtos(context),
            // --- class pure: entities (BUILTIN-8) ---
            14 => self.b_spawn(context),
            15 => self.b_remove(context),
            18 => self.b_find(context),
            22 => self.b_findradius(context),
            47 => self.b_nextent(context),
            78 => self.b_setspawnparms(context),
            // --- class state: placing (BUILTIN-9) ---
            2 => self.b_setorigin(context),
            3 => self.b_setmodel(context),
            4 => self.b_setsize(context),
            // --- class state: precaching (BUILTIN-10) ---
            19 | 76 => self.b_precache(context, Precache::Sound),
            20 | 75 => self.b_precache(context, Precache::Model),
            68 | 77 => self.b_precache_file(context),
            // --- class output: printing, commands (BUILTIN-11) ---
            23 => self.b_bprint(context),
            24 => self.b_sprint(context),
            73 => self.b_centerprint(context),
            25 => self.b_dprint(context),
            21 => self.b_stuffcmd(context),
            46 => self.b_localcmd(context),
            70 => self.b_changelevel(context),
            45 => self.b_cvar(context),
            72 => self.b_cvar_set(context),
            // --- class output: sounds, particles, lightstyles, statics (BUILTIN-12) ---
            8 => self.b_sound(context),
            74 => self.b_ambientsound(context),
            48 => self.b_particle(context),
            35 => self.b_lightstyle(context),
            69 => self.b_makestatic(context),
            // --- class output: network messages (BUILTIN-13) ---
            // WriteByte, WriteChar, WriteShort, WriteLong, WriteCoord, WriteAngle.
            52 | 53 => self.b_write(context, 1),
            57 => self.b_write(context, self.engine.profile.angle_bytes()),
            56 => self.b_write(context, self.engine.profile.coord_bytes()),
            54 => self.b_write(context, 2),
            55 => self.b_write(context, LONG_BYTES),
            58 => self.b_write_string(context),
            59 => self.b_write_entity(context),
            // --- class world: answered by DIFF-7 ---
            16 => self.b_traceline(context),
            17 => self.b_checkclient(context),
            41 => self.b_pointcontents(context),
            40 => self.b_checkbottom(context),
            44 => self.b_aim(context),
            34 => self.b_droptofloor(context),
            32 => self.b_walkmove(context),
            67 => self.b_movetogoal(context),
            // --- class pure: errors and debugging (BUILTIN-16) ---
            6 => Err(BuiltinError::from(FatalError::BreakStatement)),
            10 => self.b_error(context),
            11 => self.b_objerror(context),
            // coredump, eprint: console only; eprint's e goes through NUM_FOR_EDICT (BUILTIN-16.5).
            28 => Ok(()),
            31 => read_parm_edictnum(context, PARM0).map(|_| ()),
            29 => self.b_traceon(context),
            30 => self.b_traceoff(context),
            // 49 ChangeYaw is a pure movement builtin handled with movement.
            49 => self.b_changeyaw(context),
            // A number with no builtin is a PF_Fixme gap (BUILTIN-1.2); vkQuake's names the
            // number and the function (BUILTIN-18.2). The compiler differential has it do
            // nothing and return 0 (DIFF-12.26).
            _ => self.fixme(number, context),
        }
    }

    /// `PF_Fixme`, a table entry with no builtin (BUILTIN-1.2); vkQuake's names the number and
    /// the function (BUILTIN-18.2). The compiler differential has it do nothing and return 0
    /// (DIFF-12.26).
    fn fixme(&self, number: u32, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        match (self.engine.unimplemented, self.engine.profile) {
            (Unimplemented::ReturnsZero, _) => {
                write_return_vector(context, [0.0; qc_types::PROGS_VECTOR_SLOTS])
            }
            (Unimplemented::Error, EngineProfile::Id) => {
                Err(BuiltinError::from(RuntimeError::Unimplemented))
            }
            (Unimplemented::Error, EngineProfile::VkQuake) => {
                Err(BuiltinError::from(RuntimeError::UnimplementedBuiltin {
                    number,
                    name: called_name(context),
                }))
            }
        }
    }

    fn b_makevectors(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let ang = read_parm_vector(context, PARM0)?;
        let (forward, right, up) = math::makevectors(ang);
        write_system_vector(context, SysGlobal::VForward, forward)?;
        write_system_vector(context, SysGlobal::VRight, right)?;
        write_system_vector(context, SysGlobal::VUp, up)?;
        Ok(())
    }

    fn b_random(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let rand_value = self.engine.rng.next_rand();
        write_return_float(context, math::random(rand_value))
    }

    fn b_normalize(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let v = read_parm_vector(context, PARM0)?;
        write_return_vector(context, math::normalize(v))
    }

    fn b_vlen(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let v = read_parm_vector(context, PARM0)?;
        write_return_float(context, math::vlen(v))
    }

    fn b_vectoyaw(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let v = read_parm_vector(context, PARM0)?;
        write_return_float(context, math::vectoyaw(v))
    }

    fn b_vectoangles(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let v = read_parm_vector(context, PARM0)?;
        write_return_vector(context, math::vectoangles(v))
    }

    fn b_rint(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let f = read_parm_float(context, PARM0)?;
        write_return_float(context, math::rint(f))
    }

    fn b_floor(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let f = read_parm_float(context, PARM0)?;
        write_return_float(context, math::floor(f))
    }

    fn b_ceil(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let f = read_parm_float(context, PARM0)?;
        write_return_float(context, math::ceil(f))
    }

    fn b_fabs(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let f = read_parm_float(context, PARM0)?;
        write_return_float(context, math::fabs(f))
    }

    /// `ftos(f)` (BUILTIN-7.1): the text goes in the one engine buffer, whose value is returned.
    fn b_ftos(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let f = read_parm_float(context, PARM0)?;
        let value = self.engine.strings.set_temp(math::ftos(f).into_bytes());
        write_return_string(context, value)
    }

    /// `vtos(v)` (BUILTIN-7.2): the text goes in the one engine buffer, whose value is returned.
    fn b_vtos(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let v = read_parm_vector(context, PARM0)?;
        let value = self.engine.strings.set_temp(math::vtos(v).into_bytes());
        write_return_string(context, value)
    }

    /// `traceon()` (BUILTIN-16.4): sets the VM's trace flag, which the trace does not show
    /// (DIFF-6.7).
    fn b_traceon(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        context.machine().set_tracing(true);
        Ok(())
    }

    /// `traceoff()` (BUILTIN-16.4): clears the VM's trace flag.
    fn b_traceoff(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        context.machine().set_tracing(false);
        Ok(())
    }

    /// `spawn()` (BUILTIN-8.1): id's `ED_Alloc`, failing fatally when none is left (EDICT-6.2).
    fn b_spawn(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let now = self.engine.clock;
        let number = context
            .machine()
            .edicts_mut()
            .alloc(now)
            .map_err(|_| BuiltinError::from(FatalError::NoFreeEdicts))?
            .number();
        let value = number.to_i32().ok_or_else(invalid_entity)?;
        write_return_edict(context, value)
    }

    /// `remove(e)` (BUILTIN-8.2): id's `ED_Free`; it refuses nothing (EDICT-7.4). `e` is read
    /// with `G_EDICT` (BUILTIN-2.7), not `G_EDICTNUM`, so a free edict passes.
    fn b_remove(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let number = read_parm_edict(context, PARM0)?;
        let now = self.engine.clock;
        context.machine().edicts_mut().free(number, now);
        Ok(())
    }

    /// `find(start, fld, match)` (BUILTIN-8.3, BUILTIN-8.8): the first edict after `start`
    /// whose string field `fld` equals `match`, or the world.
    fn b_find(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        // BUILTIN-8.8: read start (G_EDICTNUM), then match, then, per examined edict, the field
        // (checking fld and the value). An examined-nothing find checks neither.
        let start = read_parm_edictnum(context, PARM0)?;
        let wanted = self.engine.read_parm_string(context, PARM2)?;
        // The raw field value is read now, but checked only when an edict is examined.
        let field_value = read_parm_raw(context, PARM1)?;
        let num_edicts = context.machine().edicts().num_edicts();
        for number in (start.index().saturating_add(1)..num_edicts).map(EdictNumber::new) {
            let is_free = context.machine().edicts().is_free(number).unwrap_or(true);
            if !is_free {
                // BUILTIN-8.8: fld is checked (invalid field) at the first examined edict.
                let field = checked_field(context, field_value)?;
                // E_STRING: the field's value is read and checked (BUILTIN-8.8, BUILTIN-2.8).
                let value = context
                    .machine()
                    .edicts()
                    .field(number, field)
                    .map(Slot::as_i32)
                    .ok_or_else(invalid_field)?;
                let text = self.engine.resolve_string(context, value)?;
                if text == wanted {
                    let found = number.to_i32().ok_or_else(invalid_entity)?;
                    return write_return_edict(context, found);
                }
            }
        }
        write_return_edict(context, 0)
    }

    /// `nextent(e)` (BUILTIN-8.4): the first non-free edict after `e`, or the world. `e` is
    /// read with `G_EDICTNUM` (BUILTIN-2.4).
    fn b_nextent(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let e = read_parm_edictnum(context, PARM0)?;
        let num_edicts = context.machine().edicts().num_edicts();
        for number in (e.index().saturating_add(1)..num_edicts).map(EdictNumber::new) {
            let is_free = context.machine().edicts().is_free(number).unwrap_or(true);
            if !is_free {
                let next = number.to_i32().ok_or_else(invalid_entity)?;
                return write_return_edict(context, next);
            }
        }
        write_return_edict(context, 0)
    }

    /// `findradius(org, rad)` (BUILTIN-8.5, BUILTIN-8.6): links the solid edicts within `rad`
    /// through their `chain` field, newest first, and returns the head.
    fn b_findradius(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let org = read_parm_vector(context, PARM0)?;
        let rad = read_parm_float(context, PARM1)?;
        let num_edicts = context.machine().edicts().num_edicts();
        let mut chain = 0_i32; // the world
        for number in (1..num_edicts).map(EdictNumber::new) {
            let is_free = context.machine().edicts().is_free(number).unwrap_or(true);
            let solid = read_field_float(context, number, SysField::Solid).unwrap_or(0.0);
            // BUILTIN-8.5: skip free edicts and those whose solid is SOLID_NOT (0).
            if !is_free && solid != 0.0 {
                let origin = read_field_vector(context, number, SysField::Origin)?;
                let mins = read_field_vector(context, number, SysField::Mins)?;
                let maxs = read_field_vector(context, number, SysField::Maxs)?;
                let d = radius_delta(org, origin, mins, maxs);
                // BUILTIN-8.5: included unless the length is greater than rad (NaN excludes).
                if math::vlen(d) <= rad {
                    let this = number.to_i32().ok_or_else(invalid_entity)?;
                    let value = context
                        .machine()
                        .edicts()
                        .edict_num(this)
                        .map_err(|_| invalid_entity())?;
                    write_field_int(context, number, SysField::Chain, chain)?;
                    chain = value.bits();
                }
            }
        }
        write_return_int(context, chain)
    }

    /// `setspawnparms(e)` (BUILTIN-8.7): copies the client slot's 16 saved spawn parms to the
    /// globals `parm1` to `parm16`. In the mock the slots hold no saved parms, so it copies the
    /// globals to themselves: the check is what QuakeC observes, and that is the client-slot
    /// range error.
    fn b_setspawnparms(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let number = read_parm_edictnum(context, PARM0)?;
        if !context.machine().edicts().is_client(number) {
            return Err(BuiltinError::from(RuntimeError::EntityNotClient));
        }
        // The mock keeps no per-slot spawn parms, so parm1..parm16 are left unchanged
        // (EDICT-11.9): nothing QuakeC can observe differs from id with empty slots.
        Ok(())
    }

    /// Links `number` into the area tree without touching triggers, writing `absmin`/`absmax`
    /// (EDICT-12.2, DIFF-5.7). Not for the world (0) or a free edict.
    fn link_edict(
        &mut self,
        context: &mut Context<'_, '_>,
        number: EdictNumber,
    ) -> Result<(), BuiltinError> {
        if number == EdictNumber::WORLD {
            return Ok(());
        }
        if context.machine().edicts().is_free(number).unwrap_or(true) {
            return Ok(());
        }
        let origin = read_field_vector(context, number, SysField::Origin)?;
        let mins = read_field_vector(context, number, SysField::Mins)?;
        let maxs = read_field_vector(context, number, SysField::Maxs)?;
        let flags = float_to_int(read_field_float(context, number, SysField::Flags).unwrap_or(0.0));
        let (wx, wz) = if flags & BUILTIN_FL_ITEM != 0 {
            (15.0_f32, 0.0_f32)
        } else {
            (1.0, 1.0)
        };
        let widen = [wx, wx, wz];
        let absmin = [
            origin[0] + mins[0] - widen[0],
            origin[1] + mins[1] - widen[1],
            origin[2] + mins[2] - widen[2],
        ];
        let absmax = [
            origin[0] + maxs[0] + widen[0],
            origin[1] + maxs[1] + widen[1],
            origin[2] + maxs[2] + widen[2],
        ];
        write_field_vector(context, number, SysField::Absmin, absmin)?;
        write_field_vector(context, number, SysField::Absmax, absmax)
    }

    /// `setorigin(e, o)` (BUILTIN-9.1): set `e`'s `origin` to `o` and link it.
    fn b_setorigin(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let number = read_parm_edict(context, PARM0)?;
        let origin = read_parm_vector(context, PARM1)?;
        write_field_vector(context, number, SysField::Origin, origin)?;
        self.link_edict(context, number)
    }

    /// `setsize(e, min, max)` (BUILTIN-9.2): checks `min <= max` per axis, then sets `mins`,
    /// `maxs`, `size` and links.
    fn b_setsize(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let number = read_parm_edict(context, PARM0)?;
        let min = read_parm_vector(context, PARM1)?;
        let max = read_parm_vector(context, PARM2)?;
        // BUILTIN-9.2: fail before writing anything when min > max on any axis; NaN passes.
        if min.iter().zip(&max).any(|(a, b)| a > b) {
            return Err(BuiltinError::from(RuntimeError::BackwardsBounds));
        }
        set_size(context, number, min, max)?;
        self.link_edict(context, number)
    }

    /// `setmodel(e, m)` (BUILTIN-9.3, BUILTIN-9.4): fail when `m` is not precached; else set
    /// `model`, `modelindex` and the size from the model's bounds.
    fn b_setmodel(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        // BUILTIN-2.9: e is read before m.
        let number = read_parm_edict(context, PARM0)?;
        let model_value = read_parm_raw(context, PARM1)?;
        let model_text = self.engine.resolve_string(context, model_value)?;
        let name = String::from_utf8_lossy(&model_text).into_owned();
        let Some(index) = self.engine.precache_index(Precache::Model, &name) else {
            return Err(BuiltinError::from(RuntimeError::NoPrecache { name }));
        };
        // BUILTIN-9.4: model is the string value itself (BUILTIN-2.6), not the list's copy.
        write_field_int(context, number, SysField::Model, model_value)?;
        let index_f = int_to_float(i32::try_from(index).unwrap_or(0));
        write_field_float(context, number, SysField::Modelindex, index_f)?;
        let bounds = self.engine.model_bounds_for(&name);
        // Set the size as setsize does, from the model's bounds (these never go backwards).
        set_size(context, number, bounds.mins, bounds.maxs)?;
        self.link_edict(context, number)
    }

    /// Whether the first byte of `text`, read as a signed char, is a space or below (BUILTIN-10.2).
    fn bad_precache_string(text: &[u8]) -> bool {
        match text.first() {
            None => true,
            Some(&byte) => byte >= 0x80 || byte <= b' ',
        }
    }

    /// `precache_sound(s)` and `precache_model(s)` (BUILTIN-10.1 to BUILTIN-10.4):
    /// loading-only, returns `s`, adds it to the list; the mock never fails to load a model
    /// (DIFF-6.3).
    fn b_precache(
        &mut self,
        context: &mut Context<'_, '_>,
        kind: Precache,
    ) -> Result<(), BuiltinError> {
        if !matches!(context.server(), qc_vm::ServerState::Loading) {
            return Err(BuiltinError::from(RuntimeError::PrecacheOutsideSpawn));
        }
        let value = read_parm_raw(context, PARM0)?;
        let text = self.engine.resolve_string(context, value)?;
        write_return_string(context, value)?;
        if Self::bad_precache_string(&text) {
            return Err(BuiltinError::from(RuntimeError::BadString));
        }
        let name = String::from_utf8_lossy(&text).into_owned();
        self.engine.precache(kind, &name).map_err(|Overflow| {
            BuiltinError::from(match kind {
                Precache::Sound => RuntimeError::SoundPrecacheOverflow,
                Precache::Model => RuntimeError::ModelPrecacheOverflow,
            })
        })
    }

    /// `precache_file(s)` (BUILTIN-10.5): returns `s` and does nothing else, at any time.
    fn b_precache_file(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        // BUILTIN-2.9: precache_file reads no string, so a bad value returns without an error.
        let value = read_parm_raw(context, PARM0)?;
        write_return_string(context, value)
    }

    /// `bprint(s)` (BUILTIN-11.1): `svc_print` and the joined text with its NUL to every active
    /// spawned client's reliable message, which the mock does not keep (DIFF-6.5).
    fn b_bprint(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        // The joined text is read (and checked) even though the reliable message is not kept.
        let _text = self.engine.var_string(context, 0)?;
        Ok(())
    }

    /// `sprint(client, s)` (BUILTIN-11.2): to one client's reliable message, not kept; a
    /// non-client prints a console message and returns.
    fn b_sprint(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        self.print_to_client(context)
    }

    /// `centerprint(client, s)` (BUILTIN-11.2): as `sprint` with `svc_centerprint`.
    fn b_centerprint(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        self.print_to_client(context)
    }

    /// The shared body of `sprint` and `centerprint` (BUILTIN-11.2).
    fn print_to_client(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let client = read_parm_edictnum(context, PARM0)?;
        if !context.machine().edicts().is_client(client) {
            // BUILTIN-11.2: a console message, then return; not an error.
            return Ok(());
        }
        // The joined text from PARM1 is read and checked; the reliable message is not kept.
        let _text = self.engine.var_string(context, 1)?;
        Ok(())
    }

    /// `dprint(s)` (BUILTIN-11.3): console only when `developer` is set; the mock has no
    /// `developer` setting, so it only reads and checks the text.
    fn b_dprint(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let _text = self.engine.var_string(context, 0)?;
        Ok(())
    }

    /// `stuffcmd(client, s)` (BUILTIN-11.4): a non-client is the runtime error `Parm 0 not a
    /// client`; otherwise the reliable message gets `svc_stufftext` and `s`, not kept.
    fn b_stuffcmd(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let client = read_parm_edictnum(context, PARM0)?;
        if !context.machine().edicts().is_client(client) {
            return Err(BuiltinError::from(RuntimeError::ParmNotClient));
        }
        let _text = self.engine.read_parm_string(context, PARM1)?;
        Ok(())
    }

    /// `localcmd(s)` (BUILTIN-11.5): append `s` (no NUL) to the command buffer; an overflow is
    /// a console message and `s` is dropped, no error.
    fn b_localcmd(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let text = self.engine.read_parm_string(context, PARM0)?;
        // The overflow is silent (BUILTIN-11.5): the text is dropped and the call succeeds.
        self.engine.append_command(&text).or(Ok(()))
    }

    /// `changelevel(s)` (BUILTIN-11.6): once per map; records it and appends `changelevel <s>`
    /// and a newline to the command buffer.
    fn b_changelevel(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        // BUILTIN-2.9: once a changelevel was issued it reads no string, so no string check.
        if self.engine.changelevel_issued {
            return Ok(());
        }
        let text = self.engine.read_parm_string(context, PARM0)?;
        self.engine.changelevel_issued = true;
        let mut command = b"changelevel ".to_vec();
        command.extend_from_slice(&text);
        command.push(b'\n');
        // As localcmd, an overflow drops the command silently (BUILTIN-11.5).
        self.engine.append_command(&command).or(Ok(()))
    }

    /// `cvar(s)` (BUILTIN-11.7): the value of setting `s`, or 0 when there is none.
    fn b_cvar(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let name_bytes = self.engine.read_parm_string(context, PARM0)?;
        let name = String::from_utf8_lossy(&name_bytes).into_owned();
        let value = self.engine.cvars.text(&name).map_or(0.0, math::q_atof);
        write_return_float(context, value)
    }

    /// `cvar_set(var, val)` (BUILTIN-11.8): set the setting; an unknown name is a console
    /// message and changes nothing.
    fn b_cvar_set(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let var_bytes = self.engine.read_parm_string(context, PARM0)?;
        let val_bytes = self.engine.read_parm_string(context, PARM1)?;
        let var = String::from_utf8_lossy(&var_bytes).into_owned();
        let val = String::from_utf8_lossy(&val_bytes).into_owned();
        // An unknown name is a console message, not an error (BUILTIN-11.8); QW-9.4: a
        // serverinfo setting's set looks its key up in a buffer QuakeC may hold and is sent.
        let _existed = self
            .engine
            .cvar_set(&var, &val)
            .map_err(BuiltinError::from)?;
        Ok(())
    }

    /// The builtin `number` of QuakeWorld's table where it is not Quake's (QW-3.2), under any
    /// profile; `None` sends the number on to the table both games share. #48 is `PF_Fixme` in
    /// QuakeWorld's table, so `particle` is not there; `logfrag` (79) and `stof` (81) are
    /// QuakeWorld's own, and `infokey` (80) and `multicast` (82) the server's (QW-3.3).
    /// The builtin `number` of Hexen II's table where it is not id's (H2-4.1), or `None` where
    /// it is.
    fn hexen2_builtin(
        &mut self,
        number: u32,
        context: &mut Context<'_, '_>,
    ) -> Option<Result<(), BuiltinError>> {
        let result = match number {
            // H2-4.2: the pure math builtins.
            9 => read_parm_vector(context, PARM0)
                .and_then(|v| write_return_vector(context, hexen2_math::normalize(v))),
            12 => read_parm_vector(context, PARM0)
                .and_then(|v| write_return_float(context, hexen2_math::vlen(v))),
            36 => read_parm_float(context, PARM0)
                .and_then(|f| write_return_float(context, hexen2_math::rint(f))),
            50 => read_parm_vector(context, PARM0)
                .and_then(|v| write_return_float(context, hexen2_math::vhlen(v))),
            61 => read_parm_float(context, PARM0)
                .and_then(|f| write_return_float(context, hexen2_math::cos(f))),
            62 => read_parm_float(context, PARM0)
                .and_then(|f| write_return_float(context, hexen2_math::sin(f))),
            83 => read_parm_float(context, PARM0)
                .and_then(|f| write_return_float(context, hexen2_math::sqrt(f))),
            90 => read_parm_vector(context, PARM0).and_then(|v| {
                let range = read_parm_vector(context, PARM1)?;
                write_return_vector(context, hexen2_math::concatv(v, range))
            }),
            93 => read_axes(context).and_then(|axes| {
                let factor = read_parm_vector(context, PARM0)?;
                write_return_vector(context, axes.v_factor(factor))
            }),
            94 => read_axes(context).and_then(|axes| {
                let min = read_parm_vector(context, PARM0)?;
                let max = read_parm_vector(context, PARM1)?;
                let draws =
                    [(); qc_types::PROGS_VECTOR_SLOTS].map(|()| self.engine.rng.next_rand());
                write_return_vector(context, axes.v_factorrange(min, max, draws))
            }),
            _ => return None,
        };
        Some(result)
    }

    fn quake_world_builtin(
        &mut self,
        number: u32,
        context: &mut Context<'_, '_>,
    ) -> Option<Result<(), BuiltinError>> {
        match number {
            3 => Some(self.b_qw_setmodel(context)),
            4 => Some(self.b_qw_setsize(context)),
            8 => Some(self.b_qw_sound(context)),
            21 => Some(self.b_qw_stuffcmd(context)),
            23 => Some(self.b_qw_bprint(context)),
            24 => Some(self.b_qw_sprint(context)),
            48 => Some(self.fixme(number, context)),
            52 | 53 | 57 => Some(self.b_qw_write(context, WriteValue::Float, 1)),
            54 | 56 => Some(self.b_qw_write(context, WriteValue::Float, 2)),
            55 => Some(self.b_qw_write(context, WriteValue::Float, LONG_BYTES)),
            58 => Some(self.b_qw_write(context, WriteValue::String, 1)),
            59 => Some(self.b_qw_write(context, WriteValue::Entity, 2)),
            70 => Some(self.b_qw_changelevel(context)),
            73 => Some(self.b_qw_centerprint(context)),
            79 => Some(Self::b_logfrag(context)),
            80 => Some(self.b_qw_infokey(context)),
            81 => Some(self.b_stof(context)),
            82 => Some(self.b_qw_multicast(context)),
            _ => None,
        }
    }

    /// QuakeWorld's `WriteByte` to `WriteEntity` (QW-3.10): a destination of exactly 1.0 is
    /// `MSG_ONE`, `msg_entity`'s client through `Write_GetClient`, whose reliable stream is not
    /// kept; any other is `WriteDest`'s, truncated: 0 `sv.datagram`, 1 `Shouldn't be at
    /// MSG_ONE`, 2 `sv.reliable_datagram`, 3 `sv.signon` only while the map loads, 4
    /// `sv.multicast`. The value is read after the destination, and `bytes` more than a
    /// string's length are written.
    fn b_qw_write(
        &mut self,
        context: &mut Context<'_, '_>,
        value: WriteValue,
        bytes: usize,
    ) -> Result<(), BuiltinError> {
        #[expect(
            clippy::float_cmp,
            reason = "spec QW-3.10: `G_FLOAT(OFS_PARM0) == MSG_ONE`"
        )]
        let one = read_parm_float(context, PARM0)? == 1.0;
        let dest = if one {
            let entity = read_system_global_entity(context, SysGlobal::MsgEntity)?;
            let number = entity_num_for(context, entity)?;
            if !(1..=QW_LIMIT_MAX_CLIENTS).contains(&number.index()) {
                return Err(BuiltinError::from(RuntimeError::WriteDestNotClient));
            }
            MessageDest::One
        } else {
            match read_parm_int(context, PARM0)? {
                0 => MessageDest::Broadcast,
                1 => return Err(BuiltinError::from(FatalError::MsgOne)),
                2 => MessageDest::All,
                3 if self.engine.server_active => {
                    return Err(BuiltinError::from(RuntimeError::MsgInitAfterLoading));
                }
                3 => MessageDest::Init,
                4 => MessageDest::Multicast,
                _ => return Err(BuiltinError::from(RuntimeError::WriteDestBad)),
            }
        };
        let length = match value {
            WriteValue::Float => {
                let _value = read_parm_float(context, PARM1)?;
                bytes
            }
            WriteValue::String => self
                .engine
                .read_parm_string(context, PARM1)?
                .len()
                .saturating_add(bytes),
            WriteValue::Entity => {
                let _number = read_parm_edictnum(context, PARM1)?;
                bytes
            }
        };
        self.write_bytes(context, dest, length)
    }

    /// `multicast(where, set)`, QuakeWorld's `PF_multicast` and `SV_Multicast` (QW-3.10): a
    /// kind other than `MULTICAST_ALL` to `MULTICAST_PVS_R`, 0 to 5, is `SV_Error`; the bytes go
    /// to each client's datagram or reliable stream, which are not kept, and `sv.multicast` is
    /// cleared.
    fn b_qw_multicast(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let _origin = read_parm_vector(context, PARM0)?;
        let to = read_parm_int(context, PARM1)?;
        if !(0..=QW_MULTICAST_PVS_R).contains(&to) {
            return Err(BuiltinError::from(FatalError::MulticastTo { to }));
        }
        self.engine.buffers.multicast = 0;
        Ok(())
    }

    /// `setmodel(e, m)`, QuakeWorld's `PF_setmodel` (QW-3.6): Quake's precache check, `model`
    /// and `modelindex`; only an inline model, `*n`, sets the size from its bounds and links.
    fn b_qw_setmodel(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let number = read_parm_edict(context, PARM0)?;
        let model_value = read_parm_raw(context, PARM1)?;
        let model_text = self.engine.resolve_string(context, model_value)?;
        let name = String::from_utf8_lossy(&model_text).into_owned();
        let Some(index) = self.engine.precache_index(Precache::Model, &name) else {
            return Err(BuiltinError::from(RuntimeError::NoPrecache { name }));
        };
        write_field_int(context, number, SysField::Model, model_value)?;
        let index_f = int_to_float(i32::try_from(index).unwrap_or(0));
        write_field_float(context, number, SysField::Modelindex, index_f)?;
        if model_text.first() != Some(&INLINE_MODEL_PREFIX) {
            return Ok(());
        }
        let bounds = self.engine.model_bounds_for(&name);
        set_size(context, number, bounds.mins, bounds.maxs)?;
        self.link_edict(context, number)
    }

    /// `setsize(e, min, max)`, QuakeWorld's `PF_setsize` (QW-3.7): `mins`, `maxs` and `size`
    /// set and the edict linked, with no test of backwards bounds.
    fn b_qw_setsize(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let number = read_parm_edict(context, PARM0)?;
        let min = read_parm_vector(context, PARM1)?;
        let max = read_parm_vector(context, PARM2)?;
        set_size(context, number, min, max)?;
        self.link_edict(context, number)
    }

    /// `sound(e, chan, samp, vol, atten)`, QuakeWorld's `PF_sound` and `SV_StartSound`
    /// (QW-3.8): the sample read, then the volume, attenuation and channel, up to 15, checked in
    /// that order; a sample
    /// not precached does nothing; then `e` through `NUM_FOR_EDICT`. The message goes to the
    /// multicast buffer, which the mock does not keep.
    fn b_qw_sound(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let chan = read_parm_int(context, PARM1)?;
        let samp = self.engine.read_parm_string(context, PARM2)?;
        let volume = float_to_int(read_parm_float(context, PARM3)? * VOLUME_SCALE);
        let atten = read_parm_float(context, PARM4)?;
        if !(0..=SOUND_MAX_VOLUME).contains(&volume) {
            return Err(BuiltinError::from(FatalError::SoundVolume { volume }));
        }
        if atten < 0.0 || atten > MAX_ATTENUATION {
            return Err(BuiltinError::from(FatalError::SoundAttenuation { atten }));
        }
        if !(0..=QW_MAX_CHANNEL).contains(&chan) {
            return Err(BuiltinError::from(FatalError::SoundChannel {
                channel: chan,
            }));
        }
        let name = String::from_utf8_lossy(&samp).into_owned();
        if self
            .engine
            .precache_index(Precache::Sound, &name)
            .filter(|&i| i >= 1)
            .is_none()
        {
            return Ok(());
        }
        read_parm_edictnum(context, PARM0)?;
        Ok(())
    }

    /// `infokey(e, key)`, QuakeWorld's `PF_infokey` (QW-9.6): for the world, the serverinfo's
    /// value, or `localinfo`'s when that is empty; for a client, its address for `ip`, its
    /// ping for `ping`, else its `userinfo`'s value; for any other edict, `""`. The string is
    /// the buffer id's code returns it from.
    fn b_qw_infokey(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let ent = read_parm_edictnum(context, PARM0)?.index();
        let key = self.engine.read_parm_string(context, PARM1)?;
        let key = cstr(&key);
        let info = self.engine.cvars.info_mut();
        let found = |value: InfoValue| match value {
            InfoValue::Missing => (StaticBuffer::Empty, Vec::new()),
            InfoValue::Found { buffer, text } => (StaticBuffer::InfoValue(buffer), text),
        };
        let (buffer, text) = match ent.checked_sub(1) {
            None => {
                let server = info.value_for_key(InfoTable::Server, key);
                found(if server.text().is_empty() {
                    info.value_for_key(InfoTable::Local, key)
                } else {
                    server
                })
            }
            Some(slot) if slot < QW_LIMIT_MAX_CLIENTS => match (ClientSlot::new(slot), key) {
                (slot, b"ip") => (StaticBuffer::InfoKeyOther, info.address(slot).to_vec()),
                (slot, b"ping") => (
                    StaticBuffer::InfoKeyOther,
                    info.ping(slot).to_string().into_bytes(),
                ),
                (slot, _) => found(info.value_for_key(InfoTable::User(slot), key)),
            },
            Some(_) => (StaticBuffer::Empty, Vec::new()),
        };
        let value = self.engine.strings.set_static(buffer, text);
        self.engine.strings.pr_set_string(SetString::Static(buffer));
        self.engine.sync_info_buffers();
        write_return_string(context, value)
    }

    /// `stuffcmd(e, s)`, QuakeWorld's `PF_stuffcmd` (QW-3.9): a non-client is `Parm 0 not a
    /// client`; the text `disconnect\n` marks the client to be dropped as the frame's messages
    /// are sent, `cl->drop = true;`, and any other goes to its reliable message.
    fn b_qw_stuffcmd(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let client = read_parm_edictnum(context, PARM0)?;
        if !context.machine().edicts().is_client(client) {
            return Err(BuiltinError::from(RuntimeError::ParmNotClient));
        }
        let text = self.engine.read_parm_string(context, PARM1)?;
        if cstr(&text) == b"disconnect\n" {
            self.engine.drops.insert(client.index().saturating_sub(1));
        }
        Ok(())
    }

    /// `bprint(level, s...)`, QuakeWorld's `PF_bprint` (QW-3.9): the level, then the text from
    /// the second parameter, to every client whose `msg` level it reaches.
    fn b_qw_bprint(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let _level = read_parm_float(context, PARM0)?;
        let _text = self.engine.var_string(context, 1)?;
        Ok(())
    }

    /// `sprint(e, level, s...)`, QuakeWorld's `PF_sprint` (QW-3.9): the edict, the level and the
    /// text from the third parameter read, then a non-client prints "tried to sprint to a
    /// non-client" and returns.
    fn b_qw_sprint(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let _client = read_parm_edictnum(context, PARM0)?;
        let _level = read_parm_float(context, PARM1)?;
        let _text = self.engine.var_string(context, 2)?;
        Ok(())
    }

    /// `centerprint(e, s...)`, QuakeWorld's `PF_centerprint` (QW-3.9): the text from the second
    /// parameter is read before the edict is checked, and a non-client prints "tried to sprint
    /// to a non-client" and returns.
    fn b_qw_centerprint(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let _client = read_parm_edictnum(context, PARM0)?;
        let _text = self.engine.var_string(context, 1)?;
        Ok(())
    }

    /// `changelevel(s)`, QuakeWorld's `PF_changelevel` (QW-3.9): once a level, `if
    /// (svs.spawncount == last_spawncount) return;`, `map <s>` and a newline appended to the
    /// command buffer.
    fn b_qw_changelevel(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        if self.engine.changelevel_issued {
            return Ok(());
        }
        self.engine.changelevel_issued = true;
        let text = self.engine.read_parm_string(context, PARM0)?;
        let mut command = b"map ".to_vec();
        command.extend_from_slice(cstr(&text));
        command.push(b'\n');
        self.engine.append_command(&command).or(Ok(()))
    }

    /// `logfrag(killer, killed)`, QuakeWorld's `PF_logfrag` (QW-3.3): both edicts through
    /// `NUM_FOR_EDICT`, then, for two clients, a line in the frag log, which the mock does not
    /// keep.
    fn b_logfrag(context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        read_parm_edictnum(context, PARM0)?;
        read_parm_edictnum(context, PARM1)?;
        Ok(())
    }

    /// The extension builtin `number` under vkQuake's profile, when the mock ports it
    /// (BUILTIN-18.1); `None` sends the number on to id's table. `clientstat` (232) and
    /// `globalstat` (233) only choose what a client's stats send, so they read their last
    /// parameter, `globalstat`'s a string, and keep nothing (BUILTIN-18.5). `print` (339) only
    /// writes to the console, so it reads its strings (BUILTIN-18.13).
    fn vkquake_extension(
        &mut self,
        number: u32,
        context: &mut Context<'_, '_>,
    ) -> Option<Result<(), BuiltinError>> {
        match number {
            8 => Some(self.b_vk_sound(context)),
            48 => Some(self.b_vk_particle(context)),
            60 => Some(Self::b_unary(context, vkstrings::sin)),
            69 => Some(self.b_vk_makestatic(context)),
            74 => Some(self.b_vk_ambientsound(context)),
            82 => Some(self.b_multicast(context)),
            90 => Some(self.b_tracebox(context)),
            80 => Some(self.b_infokey(context)),
            81 => Some(self.b_stof(context)),
            93 => Some(self.b_registercvar(context)),
            94 => Some(Self::b_extreme(context, Extreme::Min)),
            95 => Some(Self::b_extreme(context, Extreme::Max)),
            96 => Some(Self::b_bound(context)),
            97 => Some(Self::b_binary(context, vkstrings::pow)),
            99 => Some(self.b_checkextension(context)),
            110 => Some(self.b_fopen(context)),
            111 => Some(self.b_fclose(context)),
            112 => Some(self.b_fgets(context)),
            113 => Some(self.b_fputs(context)),
            114 => Some(self.b_strlen(context)),
            115 => Some(self.b_strcat(context)),
            116 => Some(self.b_substring(context)),
            118 => Some(self.b_strzone(context)),
            119 => Some(self.b_strunzone(context)),
            213 => Some(self.b_forceinfokey(context)),
            440 => Some(self.b_clientcommand(context)),
            453 => Some(self.b_dropclient(context)),
            513 => Some(write_return_vector(
                context,
                [0.0; qc_types::PROGS_VECTOR_SLOTS],
            )),
            221 => Some(self.b_strstrofs(context)),
            222 => Some(self.b_str2chr(context)),
            223 => Some(self.b_chr2str(context)),
            225 => Some(self.b_strpad(context)),
            224 => Some(self.b_strconv(context)),
            228 => Some(self.b_strncmp(context, Case::Upper)),
            229 | 230 => Some(self.b_strncmp(context, Case::Lower)),
            339 => Some(self.engine.joined_string(context, PARM0).map(|_| ())),
            441 | 514 => Some(self.b_tokenize(context)),
            442 => Some(self.b_argv(context)),
            448 => Some(self.b_cvar_string(context)),
            479 => Some(self.b_tokenizebyseparator(context)),
            515 => Some(self.b_argv_index(context, Edge::Start)),
            516 => Some(self.b_argv_index(context, Edge::End)),
            455 => Some(self.b_clienttype(context)),
            460 => Some(self.b_buf_create(context)),
            461 => Some(self.b_buf_del(context)),
            462 => Some(self.b_buf_getsize(context)),
            466 => Some(self.b_bufstr_get(context)),
            468 => Some(self.b_bufstr_add(context)),
            478 => Some(self.b_strftime(context)),
            480 => Some(self.b_strcase(context, Case::Lower)),
            481 => Some(self.b_strcase(context, Case::Upper)),
            512 => Some(Self::b_num_for_edict(context)),
            627 => Some(self.b_sprintf(context)),
            232 => Some(read_parm(context, 2).map(|_| ())),
            245 => Some(Self::b_binary(context, vkstrings::modulo)),
            353 => Some(Self::b_wasfreed(context)),
            484 => Some(self.b_strreplace(context)),
            503 => Some(self.b_whichpack(context)),
            510 => Some(self.b_string_map(context, vkstrings::uri_escape)),
            511 => Some(self.b_string_map(context, vkstrings::uri_unescape)),
            233 => Some(self.engine.read_parm_string(context, PARM2).map(|_| ())),
            _ => None,
        }
    }

    /// `registercvar(name, value)`, vkQuake's `PF_registercvar` (BUILTIN-18.6): the value it
    /// gives a new setting is `name` again when the call has a second argument, as its
    /// `G_STRING (OFS_PARM0)` reads it, and empty when it has none.
    fn b_registercvar(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let name = self.engine.read_parm_string(context, PARM0)?;
        let value = if context.machine().argc() > 1 {
            self.engine.read_parm_string(context, PARM0)?
        } else {
            Vec::new()
        };
        self.engine.cvars.create(
            &String::from_utf8_lossy(&name),
            &String::from_utf8_lossy(&value),
        );
        Ok(())
    }

    /// `strftime(uselocaltime, format, ...)`, vkQuake's `PF_strftime` at the mock's instant
    /// (BUILTIN-18.7): a new engine string holding `format` written out.
    fn b_strftime(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let format = self.engine.read_parm_string(context, PARM1)?;
        let value = self.engine.strings.make(strftime::strftime(&format));
        write_return_string(context, value)
    }

    /// `sprintf(format, ...)`, vkQuake's `PF_sprintf` (BUILTIN-18.8): a new engine string
    /// holding `format` written out with the arguments after it.
    fn b_sprintf(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let format = self.engine.read_parm_string(context, PARM0)?;
        let text = {
            let mut args = ParmArgs {
                context: &mut *context,
                engine: &self.engine,
            };
            printf::sprintf(&format, 1, &mut args)?
        };
        let value = self.engine.strings.make(text);
        write_return_string(context, value)
    }

    /// `infokey(e, key)`, vkQuake's `PF_infokey_s` (BUILTIN-18.30): the world's `*version`, an
    /// active client's fixed keys, and 0 for any other.
    fn b_infokey(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let ent = read_parm_edictnum(context, PARM0)?.index();
        let key = self.engine.read_parm_string(context, PARM1)?;
        let active = ent
            .checked_sub(1)
            .is_some_and(|slot| self.engine.clients_active.get(slot) == Some(&true));
        let client = self
            .engine
            .clients
            .get(ClientSlot::new(ent.saturating_sub(1)));
        let colors = client.colors();
        let text: Option<Vec<u8>> = if ent == 0 {
            (cstr(&key) == b"*version").then(|| b"vkQuake 1.37.1".to_vec())
        } else if active {
            match cstr(&key) {
                b"ip" => Some(b"LOCAL".to_vec()),
                b"ping" => Some(b"0.000000".to_vec()),
                b"protocol" => Some(b"rmq999".to_vec()),
                b"name" => Some(client.name().to_vec()),
                b"topcolor" => Some(format!("{}", colors >> 4).into_bytes()),
                b"bottomcolor" => Some(format!("{}", colors & 15).into_bytes()),
                b"team" => Some(format!("t{}", (colors & 15).saturating_add(1)).into_bytes()),
                b"*VIP" | b"*spectator" => Some(Vec::new()),
                b"csqcactive" => Some(b"0".to_vec()),
                _ => None,
            }
        } else {
            None
        };
        let value = match text {
            Some(text) => self.engine.strings.make(text),
            None => 0,
        };
        write_return_string(context, value)
    }

    /// `cvar_string(name)`, vkQuake's `PF_cvar_string` (BUILTIN-18.11): a new string holding
    /// the setting's text, the game's directory for `game`, and 0 for any other name.
    fn b_cvar_string(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let name = self.engine.read_parm_string(context, PARM0)?;
        let name = String::from_utf8_lossy(&name);
        let text = match self.engine.cvars.text(&name) {
            Some(text) => Some(text.as_bytes().to_vec()),
            None if name == "game" => Some(b"id1".to_vec()),
            None => None,
        };
        let value = match text {
            Some(mut text) => {
                text.truncate(STRINGTEMP_TEXT);
                self.engine.strings.make(text)
            }
            None => 0,
        };
        write_return_string(context, value)
    }

    /// `min(a, b, ...)` and `max(a, b, ...)`, vkQuake's `PF_min` and `PF_max` (BUILTIN-18.15):
    /// the first argument, replaced by each later one the call passed that is below it (above
    /// it), so a NaN is replaced only when it comes first.
    fn b_extreme(context: &mut Context<'_, '_>, extreme: Extreme) -> Result<(), BuiltinError> {
        let mut r = read_parm_float(context, PARM0)?;
        let argc = u16::try_from(context.machine().argc()).unwrap_or(u16::MAX);
        for n in 1..argc {
            let v = read_parm_float(context, n)?;
            let replace = match extreme {
                Extreme::Min => r > v,
                Extreme::Max => r < v,
            };
            if replace {
                r = v;
            }
        }
        write_return_float(context, r)
    }

    /// `bound(min, value, max)`, vkQuake's `PF_bound` (BUILTIN-18.15): `value` lowered to
    /// `max`, then raised to `min`.
    fn b_bound(context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let low = read_parm_float(context, PARM0)?;
        let mut value = read_parm_float(context, PARM1)?;
        let high = read_parm_float(context, PARM2)?;
        if value > high {
            value = high;
        }
        if value < low {
            value = low;
        }
        write_return_float(context, value)
    }

    /// `strtolower(s)` and `strtoupper(s)`, vkQuake's `PF_strtolower` and `PF_strtoupper`
    /// (BUILTIN-18.16): a new string of `s` with its ASCII letters in that case, cut to 1023
    /// bytes.
    fn b_strcase(&mut self, context: &mut Context<'_, '_>, case: Case) -> Result<(), BuiltinError> {
        let mut text = self.engine.read_parm_string(context, PARM0)?;
        text.truncate(STRINGTEMP_TEXT);
        match case {
            Case::Lower => text.make_ascii_lowercase(),
            Case::Upper => text.make_ascii_uppercase(),
        }
        let value = self.engine.strings.make(text);
        write_return_string(context, value)
    }

    /// `strconv(ccase, redalpha, rednum, s, ...)`, vkQuake's `PF_strconv` (BUILTIN-18.17): a new
    /// string of the strings from the fourth argument on, joined, converted byte by byte.
    fn b_strconv(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let ccase = read_parm_int(context, PARM0)?;
        let redalpha = read_parm_int(context, PARM1)?;
        let rednum = read_parm_int(context, PARM2)?;
        let text = self.engine.joined_string(context, PARM3)?;
        let value = self
            .engine
            .strings
            .make(strconv::strconv(ccase, redalpha, rednum, &text));
        write_return_string(context, value)
    }

    /// `clienttype(e)`, vkQuake's `PF_clienttype` (BUILTIN-18.20): 3 for no client slot, 1 for
    /// an active client, every one of the mock's being a real one, 0 for an empty slot.
    fn b_clienttype(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let number = read_parm_edictnum(context, PARM0)?.index();
        let value = match number.checked_sub(1) {
            Some(slot) if slot < self.engine.clients_active.len() => {
                if self.engine.clients_active.get(slot) == Some(&true) {
                    1.0
                } else {
                    0.0
                }
            }
            Some(_) | None => CLIENTTYPE_NONE,
        };
        write_return_float(context, value)
    }

    /// `strlen(s)`, vkQuake's `PF_strlen` (BUILTIN-18.21): `s`'s length in bytes.
    fn b_strlen(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let text = self.engine.read_parm_string(context, PARM0)?;
        let len = text.iter().position(|&b| b == 0).unwrap_or(text.len());
        #[expect(
            clippy::cast_precision_loss,
            reason = "BUILTIN-18.21: C's (float) of a size_t rounds to nearest, as this does"
        )]
        let value = len as f32;
        write_return_float(context, value)
    }

    /// `strcat(s, ...)`, vkQuake's `PF_strcat` (BUILTIN-18.21): the strings joined with
    /// `q_strlcat` into 1024 bytes, stopping at the first that does not fit.
    fn b_strcat(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let mut out = Vec::new();
        let argc = u16::try_from(context.machine().argc()).unwrap_or(u16::MAX);
        for n in 0..argc {
            let part = self.engine.read_parm_string(context, n)?;
            let part = part.split(|&b| b == 0).next().unwrap_or_default();
            out.extend_from_slice(part);
            if out.len() >= STRINGTEMP_LENGTH {
                out.truncate(STRINGTEMP_TEXT);
                break;
            }
        }
        let value = self.engine.strings.make(out);
        write_return_string(context, value)
    }

    /// `substring(s, start, length)`, vkQuake's `PF_substring` (BUILTIN-18.21).
    fn b_substring(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let text = self.engine.read_parm_string(context, PARM0)?;
        let text = text.split(|&b| b == 0).next().unwrap_or_default().to_vec();
        let mut start = read_parm_int(context, PARM1)?;
        let mut length = read_parm_int(context, PARM2)?;
        let slen = i32::try_from(text.len()).unwrap_or(i32::MAX);
        if start < 0 {
            start = slen.wrapping_add(start);
        }
        if length < 0 {
            length = slen
                .wrapping_sub(start)
                .wrapping_add(length.wrapping_add(1));
        }
        start = start.max(0);
        let piece = if start >= slen || length <= 0 {
            Vec::new()
        } else {
            let rest = slen.wrapping_sub(start);
            let take = length.min(rest).min(STRINGTEMP_TEXT_I32);
            let from = usize::try_from(start).unwrap_or(0);
            let to = from.saturating_add(usize::try_from(take).unwrap_or(0));
            text.get(from..to).unwrap_or_default().to_vec()
        };
        let value = self.engine.strings.make(piece);
        write_return_string(context, value)
    }

    /// `strncmp(a, b, len, aofs, bofs)`, vkQuake's `PF_strncmp`, and with `Case::Lower`
    /// `strcasecmp` and `strncasecmp`, its `PF_strncasecmp` (BUILTIN-18.22).
    fn b_strncmp(&mut self, context: &mut Context<'_, '_>, case: Case) -> Result<(), BuiltinError> {
        let a = self.engine.read_parm_string(context, PARM0)?;
        let b = self.engine.read_parm_string(context, PARM1)?;
        let a = c_str(&a);
        let b = c_str(&b);
        let argc = context.machine().argc();
        let (a, n) = if argc > 2 {
            let len = read_parm_int(context, PARM2)?;
            let aofs = if argc > usize::from(PARM3) {
                read_parm_int(context, PARM3)?
            } else {
                0
            };
            let alen = i32::try_from(a.len()).unwrap_or(i32::MAX);
            let aofs = if aofs < 0 || (aofs != 0 && aofs > alen) {
                alen
            } else {
                aofs
            };
            let from = usize::try_from(aofs).unwrap_or(0);
            // `(size_t) len`: a negative length is past any string.
            (a.get(from..).unwrap_or_default(), usize::try_from(len).ok())
        } else {
            (a, None)
        };
        let result = match case {
            Case::Upper => cstring::strncmp(a, b, n),
            Case::Lower => cstring::strncasecmp(a, b, n),
        };
        #[expect(
            clippy::cast_precision_loss,
            reason = "BUILTIN-18.22: a byte difference is small enough for a float"
        )]
        let value = result as f32;
        write_return_float(context, value)
    }

    /// `strstrofs(s, sub, firstofs)`, vkQuake's `PF_strstrofs` (BUILTIN-18.22).
    fn b_strstrofs(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let text = self.engine.read_parm_string(context, PARM0)?;
        let needle = self.engine.read_parm_string(context, PARM1)?;
        let (text, needle) = (c_str(&text), c_str(&needle));
        let first = if context.machine().argc() > 2 {
            read_parm_int(context, PARM2)?
        } else {
            0
        };
        let len = i32::try_from(text.len()).unwrap_or(i32::MAX);
        let found = if first != 0 && (first < 0 || first > len) {
            None
        } else {
            let from = usize::try_from(first).unwrap_or(0);
            cstring::strstr(text.get(from..).unwrap_or_default(), needle)
                .map(|at| at.saturating_add(from))
        };
        let value = found
            .and_then(|at| u16::try_from(at).ok())
            .map_or(-1.0, f32::from);
        write_return_float(context, value)
    }

    /// `num_for_edict(e)`, vkQuake's `PF_num_for_edict` (BUILTIN-18.18): `e`'s number.
    fn b_num_for_edict(context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let number = read_parm_edictnum(context, PARM0)?;
        let value = u16::try_from(number.index()).map_or(f32::MAX, f32::from);
        write_return_float(context, value)
    }

    /// `stof(s)`, vkQuake's and QuakeWorld's `PF_stof` (BUILTIN-18.25, QW-3.3): C's `atof` of
    /// `s`, as a float.
    fn b_stof(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let text = self.engine.read_parm_string(context, PARM0)?;
        #[expect(
            clippy::cast_possible_truncation,
            reason = "BUILTIN-18.25: G_FLOAT of a double rounds it to the nearest float, as here"
        )]
        let value = atof(&text) as f32;
        write_return_float(context, value)
    }

    /// `checkextension(name)`, vkQuake's `PF_checkextension` (BUILTIN-18.14): 1 for a name of
    /// [`VKQUAKE_EXTENSIONS`] whose `pr_ext_NAME` setting, made with 1 if missing, is not 0.
    fn b_checkextension(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let name = self.engine.read_parm_string(context, PARM0)?;
        let name = String::from_utf8_lossy(&name);
        let found = if VKQUAKE_EXTENSIONS.contains(&name.as_ref()) {
            let setting = format!("pr_ext_{}", name.to_ascii_lowercase());
            self.engine.cvars.create(&setting, "1");
            self.engine.cvars.text(&setting).map_or(0.0, math::q_atof) != 0.0
        } else {
            false
        };
        write_return_float(context, if found { 1.0 } else { 0.0 })
    }

    /// `tokenize(s)` (#441) and `tokenize_console(s)` (#514), vkQuake's `PF_Tokenize` and
    /// `PF_tokenize_console`, both `tokenizeqc` (BUILTIN-18.23): the word count.
    fn b_tokenize(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let text = self.engine.read_parm_string(context, PARM0)?;
        let count = self.engine.tokens.tokenize(&text);
        write_return_float(context, f32_of_count(count))
    }

    /// `tokenizebyseparator(s, separator, ...)` (#479), vkQuake's `PF_tokenizebyseparator`
    /// (BUILTIN-18.24): the separators are the arguments after `s`, at most seven.
    fn b_tokenizebyseparator(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let text = self.engine.read_parm_string(context, PARM0)?;
        let given = context.machine().argc().saturating_sub(1);
        let mut separators = Vec::new();
        for n in 1..=given.min(MAX_SEPARATORS) {
            let n = u16::try_from(n).unwrap_or(u16::MAX);
            let sep = self.engine.read_parm_string(context, n)?;
            separators.push(c_str(&sep).to_vec());
        }
        let count = self.engine.tokens.split(c_str(&text), &separators);
        write_return_float(context, f32_of_count(count))
    }

    /// `argv(n)` (#442), vkQuake's `PF_ArgV` (BUILTIN-18.23): a temporary string of token
    /// `n`, or the null string 0.
    fn b_argv(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let index = TokenIndex::new(read_parm_int(context, PARM0)?);
        match self.engine.tokens.argv(index) {
            Some(text) => {
                let value = self.engine.strings.make(text);
                write_return_string(context, value)
            }
            None => write_return_string(context, 0),
        }
    }

    /// `argv_start_index(n)` (#515) and `argv_end_index(n)` (#516), vkQuake's
    /// `PF_argv_start_index` and `PF_argv_end_index` (BUILTIN-18.23): the byte, or -1.
    fn b_argv_index(
        &mut self,
        context: &mut Context<'_, '_>,
        edge: Edge,
    ) -> Result<(), BuiltinError> {
        let index = TokenIndex::new(read_parm_int(context, PARM0)?);
        let at = match edge {
            Edge::Start => self.engine.tokens.start(index),
            Edge::End => self.engine.tokens.end(index),
        };
        let at = i32::try_from(at).unwrap_or(i32::MAX);
        write_return_float(context, int_to_float(at))
    }

    /// `fopen(name, mode)`, vkQuake's `PF_fopen` (BUILTIN-18.36): `name` through `G_STRING`
    /// and the mode through `(int)`, then the handle, or -1.
    fn b_fopen(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let name = self.engine.read_parm_string(context, PARM0)?;
        let mode = read_parm_int(context, PARM1)?;
        let handle = self.engine.files.open(cstr(&name), mode);
        write_return_float(context, handle)
    }

    /// `fgets(handle)`, vkQuake's `PF_fgets` (BUILTIN-18.37): the next line as a new string, or
    /// 0.
    fn b_fgets(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let handle = read_parm_float(context, PARM0)?;
        let value = match self.engine.files.gets(handle) {
            Some(line) => self.engine.strings.make(line),
            None => 0,
        };
        write_return_string(context, value)
    }

    /// `fputs(handle, s, ...)`, vkQuake's `PF_fputs` (BUILTIN-18.37): the strings from the
    /// second joined (`PF_VarString (1)`), each checked, then written.
    fn b_fputs(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let handle = read_parm_float(context, PARM0)?;
        let text = self.engine.joined_string(context, PARM1)?;
        self.engine.files.puts(handle, cstr(&text));
        Ok(())
    }

    /// `fclose(handle)`, vkQuake's `PF_fclose` (BUILTIN-18.37).
    fn b_fclose(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let handle = read_parm_float(context, PARM0)?;
        self.engine.files.close(handle);
        Ok(())
    }

    /// `whichpack(name)`, vkQuake's `PF_whichpack` (BUILTIN-18.38): the game directory of a
    /// file that exists, as a new string, or 0.
    fn b_whichpack(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let name = self.engine.read_parm_string(context, PARM0)?;
        let value = match self.engine.files.which_pack(cstr(&name)) {
            Some(dir) => self.engine.strings.make(dir.to_vec()),
            None => 0,
        };
        write_return_string(context, value)
    }

    /// `strzone(s, ...)`, vkQuake's `PF_strzone` (BUILTIN-18.9): every argument's text joined,
    /// in a new string `strunzone` may free.
    fn b_strzone(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let mut text = Vec::new();
        let argc = u16::try_from(context.machine().argc()).unwrap_or(u16::MAX);
        for n in 0..argc {
            text.extend(self.engine.read_parm_string(context, n)?);
        }
        let value = self.engine.strings.zone(text);
        write_return_string(context, value)
    }

    /// `strunzone(s)`, vkQuake's `PF_strunzone` (BUILTIN-18.9): `s` is read as a string, then
    /// freed when `strzone` made it; 0 and any other string change nothing.
    fn b_strunzone(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let _text = self.engine.read_parm_string(context, PARM0)?;
        let value = read_parm_raw(context, PARM0)?;
        if value != 0 {
            let _freed = self.engine.strings.unzone(value);
        }
        Ok(())
    }

    /// `forceinfokey(player, key, value)`, vkQuake's `PF_sv_forceinfokey` and `SV_UpdateInfo`
    /// (BUILTIN-18.29): the player through `G_EDICTNUM`, then the two strings; on the world a
    /// serverinfo cvar is set as `cvar_set` sets it.
    fn b_forceinfokey(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let edict = read_parm_edictnum(context, PARM0)?;
        let key = self.engine.read_parm_string(context, PARM1)?;
        let value = self.engine.read_parm_string(context, PARM2)?;
        let key = cstr(&key);
        let value = cstr(&value);
        let maxclients = self.engine.clients_active.len();
        match edict.index() {
            0 => {
                let name = String::from_utf8_lossy(key);
                if VKQUAKE_SERVERINFO_CVARS.contains(&name.as_ref()) {
                    let _existed = self
                        .engine
                        .cvars
                        .set(&name, &String::from_utf8_lossy(value));
                }
                Ok(())
            }
            number if number <= maxclients => self.update_info(context, edict, key, value),
            _ => Ok(()),
        }
    }

    /// A float builtin of one argument: `sin` (BUILTIN-18.31).
    fn b_unary(context: &mut Context<'_, '_>, f: impl Fn(f32) -> f32) -> Result<(), BuiltinError> {
        let value = read_parm_float(context, PARM0)?;
        write_return_float(context, f(value))
    }

    /// A float builtin of two arguments: `pow` and `mod` (BUILTIN-18.31).
    fn b_binary(
        context: &mut Context<'_, '_>,
        f: impl Fn(f32, f32) -> f32,
    ) -> Result<(), BuiltinError> {
        let a = read_parm_float(context, PARM0)?;
        let b = read_parm_float(context, PARM1)?;
        write_return_float(context, f(a, b))
    }

    /// `str2chr(s, ofs)`, vkQuake's `PF_str2chr` (BUILTIN-18.32): `ofs` is read only when the
    /// call passed it, else 0.
    fn b_str2chr(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let text = self.engine.read_parm_string(context, PARM0)?;
        let ofs = if context.machine().argc() > 1 {
            read_parm_int(context, PARM1)?
        } else {
            0
        };
        write_return_float(context, vkstrings::str2chr(cstr(&text), ofs))
    }

    /// `chr2str(c, ...)`, vkQuake's `PF_chr2str` (BUILTIN-18.32): each argument the call
    /// passed, read as C's `(unsigned int)` of its float.
    fn b_chr2str(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let argc = u16::try_from(context.machine().argc()).unwrap_or(u16::MAX);
        let mut codes = Vec::new();
        for n in 0..argc {
            codes.push(vkstrings::float_to_unsigned(read_parm_float(context, n)?));
        }
        let value = self.engine.strings.make(vkstrings::chr2str(&codes));
        write_return_string(context, value)
    }

    /// `strpad(pad, s, ...)`, vkQuake's `PF_strpad` (BUILTIN-18.33): the strings from the
    /// second joined, as `PF_VarString (1)` joins them.
    fn b_strpad(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let pad = read_parm_int(context, PARM0)?;
        let text = self.engine.joined_string(context, PARM1)?;
        let value = self
            .engine
            .strings
            .make(vkstrings::strpad(pad, cstr(&text)));
        write_return_string(context, value)
    }

    /// `strreplace(search, replace, subject)`, vkQuake's `PF_strreplace` (BUILTIN-18.33).
    fn b_strreplace(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let search = self.engine.read_parm_string(context, PARM0)?;
        let replace = self.engine.read_parm_string(context, PARM1)?;
        let subject = self.engine.read_parm_string(context, PARM2)?;
        let text = vkstrings::strreplace(cstr(&search), cstr(&replace), cstr(&subject));
        let value = self.engine.strings.make(text);
        write_return_string(context, value)
    }

    /// A builtin making a new string of its one string argument: `uri_escape` and
    /// `uri_unescape` (BUILTIN-18.34).
    fn b_string_map(
        &mut self,
        context: &mut Context<'_, '_>,
        f: impl Fn(&[u8]) -> Vec<u8>,
    ) -> Result<(), BuiltinError> {
        let text = self.engine.read_parm_string(context, PARM0)?;
        let value = self.engine.strings.make(f(cstr(&text)));
        write_return_string(context, value)
    }

    /// `buf_create(type)`, vkQuake's `PF_buf_create` (BUILTIN-18.39): the type `string` when
    /// the call passed none.
    fn b_buf_create(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let string_type = if context.machine().argc() > 0 {
            self.engine.read_parm_string(context, PARM0)?
        } else {
            b"string".to_vec()
        };
        let handle = self.engine.string_buffers.create(cstr(&string_type));
        write_return_float(context, handle)
    }

    /// `buf_del(handle)`, vkQuake's `PF_buf_del` (BUILTIN-18.39).
    fn b_buf_del(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let slot = BufferSlot::new(vkstrings::float_to_unsigned(
            read_parm_float(context, PARM0)? - 1.0,
        ));
        self.engine.string_buffers.delete(slot);
        Ok(())
    }

    /// `buf_getsize(handle)`, vkQuake's `PF_buf_getsize` (BUILTIN-18.39): the slot through
    /// `(int)`; a buffer not in use leaves the return value as it was.
    fn b_buf_getsize(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let slot = float_to_int(read_parm_float(context, PARM0)? - 1.0);
        let slot = BufferSlot::new(u32::from_ne_bytes(slot.to_ne_bytes()));
        match self.engine.string_buffers.size(slot) {
            Some(size) => write_return_float(
                context,
                int_to_float(i32::try_from(size).unwrap_or(i32::MAX)),
            ),
            None => Ok(()),
        }
    }

    /// `bufstr_get(handle, index)`, vkQuake's `PF_bufstr_get` (BUILTIN-18.39): the string as a
    /// new temporary string, or 0.
    fn b_bufstr_get(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let slot = BufferSlot::new(vkstrings::float_to_unsigned(
            read_parm_float(context, PARM0)? - 1.0,
        ));
        let index = StringIndex::new(vkstrings::float_to_unsigned(read_parm_float(
            context, PARM1,
        )?));
        let value = match self.engine.string_buffers.get(slot, index) {
            Some(text) => self.engine.strings.make(text),
            None => 0,
        };
        write_return_string(context, value)
    }

    /// `bufstr_add(handle, s, order)`, vkQuake's `PF_bufstr_add` (BUILTIN-18.39): `s` read
    /// first, `order` through `(int)`, true when not 0; a buffer not in use leaves the return
    /// value as it was.
    fn b_bufstr_add(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let slot = BufferSlot::new(vkstrings::float_to_unsigned(
            read_parm_float(context, PARM0)? - 1.0,
        ));
        let text = self.engine.read_parm_string(context, PARM1)?;
        let placement = if float_to_int(read_parm_float(context, PARM2)?) == 0 {
            Placement::FirstHole
        } else {
            Placement::End
        };
        match self.engine.string_buffers.add(slot, cstr(&text), placement) {
            Some(index) => write_return_float(
                context,
                int_to_float(i32::try_from(index).unwrap_or(i32::MAX)),
            ),
            None => Ok(()),
        }
    }

    /// `sound(e, chan, samp, vol, atten)`, vkQuake's `PF_sound` and `SV_StartSound`
    /// (BUILTIN-18.41): `e` through `G_EDICT` and the sample read first; an empty sample does
    /// nothing; a volume below 0, an attenuation outside 0 to 4 or a channel outside 0 to 255
    /// is the host error; a sample not precached does nothing, then `e` through
    /// `NUM_FOR_EDICT`. The message goes to each client's datagram, which the mock does not
    /// keep.
    fn b_vk_sound(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let entity = read_parm_edict(context, PARM0)?;
        let channel = read_parm_int(context, PARM1)?;
        let sample = self.engine.read_parm_string(context, PARM2)?;
        let volume = float_to_int(read_parm_float(context, PARM3)? * VOLUME_SCALE);
        let atten = read_parm_float(context, PARM4)?;
        let sample = cstr(&sample);
        if sample.is_empty() {
            return Ok(());
        }
        if volume < 0 {
            return Err(BuiltinError::from(FatalError::SoundVolume { volume }));
        }
        if atten < 0.0 || atten > MAX_ATTENUATION {
            return Err(BuiltinError::from(FatalError::SoundAttenuation { atten }));
        }
        if !(0..=MAX_CHANNEL).contains(&channel) {
            return Err(BuiltinError::from(FatalError::SoundChannel { channel }));
        }
        let name = String::from_utf8_lossy(sample).into_owned();
        if self
            .engine
            .precache_index(Precache::Sound, &name)
            .filter(|&i| i >= 1)
            .is_none()
        {
            return Ok(());
        }
        if entity.index() >= context.machine().edicts().num_edicts() {
            return Err(num_for_edict_bad());
        }
        Ok(())
    }

    /// `particle(o, d, color, count)`, vkQuake's `PF_particle` and `SV_StartParticle`
    /// (BUILTIN-18.41): dropped when the datagram holds more than its size less 18, else 18
    /// bytes, its coordinates four each.
    fn b_vk_particle(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let _o = read_parm_vector(context, PARM0)?;
        let _d = read_parm_vector(context, PARM1)?;
        let _color = read_parm_float(context, PARM2)?;
        let _count = read_parm_float(context, PARM3)?;
        if self.engine.buffers.unreliable
            > VKQUAKE_MAX_DATAGRAM.saturating_sub(VKQUAKE_PARTICLE_BYTES)
        {
            return Ok(());
        }
        self.write_bytes(context, MessageDest::Broadcast, VKQUAKE_PARTICLE_BYTES)
    }

    /// `ambientsound(pos, samp, vol, atten)`, vkQuake's `PF_sv_ambientsound` (BUILTIN-18.41):
    /// a sample not precached, from entry 0, is a console message; any other is kept for the
    /// clients that connect, not written to a signon buffer.
    fn b_vk_ambientsound(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let _pos = read_parm_vector(context, PARM0)?;
        let _samp = self.engine.read_parm_string(context, PARM1)?;
        let _vol = read_parm_float(context, PARM2)?;
        let _atten = read_parm_float(context, PARM3)?;
        Ok(())
    }

    /// `makestatic(e)`, vkQuake's `PF_sv_makestatic` (BUILTIN-18.41): `e` through `G_EDICT`,
    /// its state kept from its fields, then freed; no signon buffer is written.
    fn b_vk_makestatic(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let number = read_parm_edict(context, PARM0)?;
        let now = self.engine.clock;
        context.machine().edicts_mut().free(number, now);
        Ok(())
    }

    /// `multicast(org, to)`, vkQuake's `PF_multicast` and `SV_Multicast` (BUILTIN-18.40):
    /// `msg_entity` through `NUM_FOR_EDICT`; `MULTICAST_INIT` (8) puts the multicast buffer in
    /// the signon buffers, a new one when it does not fit; every kind then empties the
    /// multicast buffer.
    fn b_multicast(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let _org = read_parm_vector(context, PARM0)?;
        let to = read_parm_int(context, PARM1)?;
        let value = read_system_global_entity(context, SysGlobal::MsgEntity)?;
        let _number = entity_num_for(context, value)?;
        if to == MULTICAST_INIT {
            let bytes = self.engine.buffers.multicast;
            self.engine
                .reserve_signon(bytes)
                .map_err(|Overflow| BuiltinError::from(FatalError::SignonBuffers))?;
            self.write_bytes(context, MessageDest::Init, bytes)?;
        }
        self.engine.buffers.multicast = 0;
        Ok(())
    }

    /// `tracebox(v1, mins, maxs, v2, nomonsters, ent)`, vkQuake's `PF_tracebox`
    /// (BUILTIN-18.42): a start or end holding a NaN is set to 0 0 0 in its parameter, then the
    /// mock's trace, which hits nothing (DIFF-7.1).
    fn b_tracebox(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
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
        write_system_global_float(context, SysGlobal::TraceAllsolid, 0.0)?;
        write_system_global_float(context, SysGlobal::TraceStartsolid, 0.0)?;
        write_system_global_float(context, SysGlobal::TraceFraction, 1.0)?;
        write_system_global_float(context, SysGlobal::TraceInwater, 0.0)?;
        write_system_global_float(context, SysGlobal::TraceInopen, 1.0)?;
        write_system_vector(context, SysGlobal::TraceEndpos, v2)?;
        write_system_vector(context, SysGlobal::TracePlaneNormal, [0.0, 0.0, 0.0])?;
        write_system_global_float(context, SysGlobal::TracePlaneDist, 0.0)?;
        let world = context
            .machine()
            .edicts()
            .edict_num(0)
            .map_err(|_| invalid_entity())?;
        write_system_global(context, SysGlobal::TraceEnt, Slot::from(world))
    }

    /// `dropclient(e)`, vkQuake's `PF_dropclient` and `SV_DropClient (false)` (BUILTIN-18.43):
    /// for an active client, `ClientDisconnect` runs with `self` the client, `self` is put back,
    /// and the slot is no longer active, its name emptied.
    fn b_dropclient(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let edict = read_parm_edictnum(context, PARM0)?;
        if !self.engine.client_active(edict.index()) {
            return Ok(());
        }
        let saved = read_system_global_entity(context, SysGlobal::SelfEntity)?;
        let client = context
            .machine()
            .edicts()
            .edict_num(i32::try_from(edict.index()).unwrap_or(0))
            .map_err(|_| invalid_entity())?;
        write_system_global(context, SysGlobal::SelfEntity, Slot::from(client))?;
        let disconnect = read_system_global(context, SysGlobal::Clientdisconnect)?.as_i32();
        context
            .execute_program(self, disconnect)
            .map_err(BuiltinError::Nested)?;
        write_system_global(context, SysGlobal::SelfEntity, Slot::from_i32(saved))?;
        let slot = edict.index().saturating_sub(1);
        if let Some(active) = self.engine.clients_active.get_mut(slot) {
            *active = false;
        }
        self.engine
            .clients
            .get_mut(ClientSlot::new(slot))
            .clear_name();
        Ok(())
    }

    /// `wasfreed(e)`, vkQuake's `PF_WasFreed` (BUILTIN-18.35): `e` through `G_EDICT`, then 1
    /// when it is free and 0 when not.
    fn b_wasfreed(context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let edict = read_parm_edict(context, PARM0)?;
        let free = context.machine().edicts().is_free(edict) == Some(true);
        write_return_float(context, if free { 1.0 } else { 0.0 })
    }

    /// `SV_UpdateInfo` of player `edict`'s userinfo (BUILTIN-18.27): a changed value is set and
    /// decoded, its `team` and, for a new name, its `netname` written to the edict.
    fn update_info(
        &mut self,
        context: &mut Context<'_, '_>,
        edict: EdictNumber,
        key: &[u8],
        value: &[u8],
    ) -> Result<(), BuiltinError> {
        let slot = edict.index().saturating_sub(1);
        let Some(decoded) = self
            .engine
            .clients
            .get_mut(ClientSlot::new(slot))
            .update(key, value)
        else {
            return Ok(());
        };
        write_field_float(context, edict, SysField::Team, decoded.team)?;
        if let Some(name) = decoded.netname {
            let netname = self.engine.strings.make(name);
            write_field_int(context, edict, SysField::Netname, netname)?;
        }
        Ok(())
    }

    /// `clientcommand(e, s)`, vkQuake's `PF_clientcommand` (BUILTIN-18.28): `e` through
    /// `G_EDICT` and `NUM_FOR_EDICT`, then `s` run as an active client's command by
    /// `Cmd_ExecuteString (s, src_client)`; nothing for an edict that is no active client.
    fn b_clientcommand(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let edict = read_parm_edictnum(context, PARM0)?;
        let text = self.engine.read_parm_string(context, PARM1)?;
        if !self.engine.client_active(edict.index()) {
            return Ok(());
        }
        match ClientCommand::parse(cstr(&text)) {
            ClientCommand::Setinfo { key, value } => self.update_info(context, edict, &key, &value),
            ClientCommand::Nothing => Ok(()),
        }
    }

    /// `sound(e, chan, samp, vol, atten)` (BUILTIN-12.1 to BUILTIN-12.3).
    fn b_sound(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let chan = read_parm_int(context, PARM1)?;
        let vol_f = read_parm_float(context, PARM3)?;
        let atten = read_parm_float(context, PARM4)?;
        let volume = float_to_int(vol_f * VOLUME_SCALE);
        // BUILTIN-12.1: volume, attenuation, channel checked in that order; NaN atten passes.
        if !(0..=SOUND_MAX_VOLUME).contains(&volume) {
            return Err(BuiltinError::from(FatalError::SoundVolume { volume }));
        }
        if atten < 0.0 || atten > MAX_ATTENUATION {
            return Err(BuiltinError::from(FatalError::SoundAttenuation { atten }));
        }
        if !(0..=7).contains(&chan) {
            return Err(BuiltinError::from(FatalError::SoundChannel {
                channel: chan,
            }));
        }
        // BUILTIN-12.2: drop silently when the datagram is nearly full.
        if self.engine.buffers.unreliable
            > LIMIT_MAX_DATAGRAM.saturating_sub(BUILTIN_DATAGRAM_SLACK)
        {
            return Ok(());
        }
        let samp = self.engine.read_parm_string(context, PARM2)?;
        let name = String::from_utf8_lossy(&samp).into_owned();
        // BUILTIN-12.2: not precached (from entry 1) is a console message, then return.
        if self
            .engine
            .precache_index(Precache::Sound, &name)
            .filter(|&i| i >= 1)
            .is_none()
        {
            return Ok(());
        }
        // BUILTIN-12.2: e goes through NUM_FOR_EDICT after these checks.
        let _e = read_parm_edictnum(context, PARM0)?;
        // BUILTIN-12.3: the message size varies with the flags; use the maximum, since a flag
        // is set only when the value differs from the default, which does not change the
        // overflow behaviour QuakeC observes for a buffer this far from full.
        let bytes = BUILTIN_SOUND_MAX_BYTES.saturating_sub(sound_flag_savings(volume, atten));
        self.write_bytes(context, MessageDest::Broadcast, bytes)
    }

    /// `ambientsound(pos, samp, vol, atten)` (BUILTIN-12.4): to the signon buffer; a name not
    /// precached is a console message.
    fn b_ambientsound(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let _pos = read_parm_vector(context, PARM0)?;
        let samp = self.engine.read_parm_string(context, PARM1)?;
        let _vol = read_parm_float(context, PARM2)?;
        let _atten = read_parm_float(context, PARM3)?;
        let name = String::from_utf8_lossy(&samp).into_owned();
        if self.engine.precache_index(Precache::Sound, &name).is_none() {
            return Ok(());
        }
        self.write_bytes(context, MessageDest::Init, BUILTIN_AMBIENTSOUND_BYTES)
    }

    /// `particle(o, d, color, count)` (BUILTIN-12.5): to the unreliable datagram; dropped when
    /// nearly full.
    fn b_particle(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let _o = read_parm_vector(context, PARM0)?;
        let _d = read_parm_vector(context, PARM1)?;
        let _color = read_parm_int(context, PARM2)?;
        let _count = read_parm_int(context, PARM3)?;
        if self.engine.buffers.unreliable
            > LIMIT_MAX_DATAGRAM.saturating_sub(BUILTIN_DATAGRAM_SLACK)
        {
            return Ok(());
        }
        self.write_bytes(context, MessageDest::Broadcast, BUILTIN_PARTICLE_BYTES)
    }

    /// `lightstyle(style, value)` (BUILTIN-12.6, BUILTIN-12.7): store the style; a number
    /// outside 0 to 63, or outside the room the mock was given (LIMIT-6.4), is `invalid
    /// lightstyle`.
    fn b_lightstyle(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let style = read_parm_int(context, PARM0)?;
        let value = self.engine.read_parm_string(context, PARM1)?;
        // BUILTIN-12.6: fail before storing anything for a style outside the array.
        let index = usize::try_from(style)
            .ok()
            .filter(|&n| n < self.engine.lightstyles.len())
            .ok_or_else(|| BuiltinError::from(RuntimeError::InvalidLightstyle))?;
        // BUILTIN-12.7: when active, also send svc_lightstyle to clients, not kept (DIFF-6.5).
        self.engine.set_lightstyle(index, &value);
        Ok(())
    }

    /// `makestatic(e)` (BUILTIN-12.8): append to the signon buffer, then free `e`.
    fn b_makestatic(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let number = read_parm_edictnum(context, PARM0)?;
        // BUILTIN-12.8, BUILTIN-2.9: the model text is read here (invalid string if bad);
        // 0 for an empty model, the fatal error when not precached.
        let model_value = read_field(context, number, SysField::Model)?.as_i32();
        let model_text = self.engine.resolve_string(context, model_value)?;
        let name = String::from_utf8_lossy(&model_text).into_owned();
        let _index = if name.is_empty() {
            0
        } else {
            self.engine
                .precache_index(Precache::Model, &name)
                .ok_or_else(|| BuiltinError::from(FatalError::ModelNotPrecached { name }))?
        };
        self.write_bytes(context, MessageDest::Init, BUILTIN_MAKESTATIC_BYTES)?;
        // BUILTIN-12.8: then frees e (EDICT-7.5).
        let now = self.engine.clock;
        context.machine().edicts_mut().free(number, now);
        Ok(())
    }

    /// Resolves the `Write*` destination `to` (BUILTIN-13.1): a bad destination or a non-client
    /// `MSG_ONE` is a runtime error.
    fn write_dest(&mut self, context: &mut Context<'_, '_>) -> Result<MessageDest, BuiltinError> {
        let to = read_parm_int(context, PARM0)?;
        match to {
            0 => Ok(MessageDest::Broadcast),
            1 => {
                let value = read_system_global_entity(context, SysGlobal::MsgEntity)?;
                let number = entity_num_for(context, value)?;
                if !context.machine().edicts().is_client(number) {
                    return Err(BuiltinError::from(RuntimeError::WriteDestNotClient));
                }
                Ok(MessageDest::One)
            }
            2 => Ok(MessageDest::All),
            3 => Ok(MessageDest::Init),
            4 | 5 if self.engine.profile == EngineProfile::VkQuake => Ok(MessageDest::Multicast),
            _ => Err(BuiltinError::from(RuntimeError::WriteDestBad)),
        }
    }

    /// Appends `len` bytes of a message to the destination, failing on overflow: by
    /// QuakeWorld's buffers under its progs (QW-3.10), else by the profile's (BUILTIN-13.3).
    fn write_bytes(
        &mut self,
        context: &Context<'_, '_>,
        dest: MessageDest,
        len: usize,
    ) -> Result<(), BuiltinError> {
        if context.machine_view().edicts().layout().game() == Game::QuakeWorld {
            return self
                .engine
                .append_quake_world_message(dest, len)
                .map_err(|overflow| BuiltinError::from(overflow.fatal(len)));
        }
        self.engine
            .append_message(dest, len)
            .map_err(|Overflow| BuiltinError::from(FatalError::MessageOverflow))
    }

    /// `WriteByte`, `WriteChar`, `WriteShort`, `WriteLong`, `WriteCoord` and `WriteAngle`
    /// (BUILTIN-13.1, BUILTIN-13.2): the destination, then the value, then `len` bytes.
    fn b_write(&mut self, context: &mut Context<'_, '_>, len: usize) -> Result<(), BuiltinError> {
        let dest = self.write_dest(context)?;
        let _value = read_parm(context, 1)?;
        self.write_bytes(context, dest, len)
    }

    /// `WriteString(to, s)` (BUILTIN-13.2, BUILTIN-2.10): the destination is read before the
    /// string, so a bad destination and a bad string give the destination's error.
    fn b_write_string(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let dest = self.write_dest(context)?;
        let text = self.engine.read_parm_string(context, PARM1)?;
        // RRE-1.9: `MSG_WriteString (WriteDest(), LOC_GetString (G_STRING (OFS_PARM1)))`.
        let text = if self.engine.localization.is_empty() {
            text
        } else {
            self.engine.localization.loc_get_string(&text).to_vec()
        };
        self.write_bytes(context, dest, text.len().saturating_add(1))
    }

    /// `WriteEntity(to, e)` (BUILTIN-13.2, BUILTIN-2.10): the destination first, then `e`
    /// through `NUM_FOR_EDICT`.
    fn b_write_entity(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let dest = self.write_dest(context)?;
        let value = read_parm_raw(context, PARM1)?;
        let _number = entity_num_for(context, value)?;
        self.write_bytes(context, dest, 2)
    }

    /// `traceline(v1, v2, nomonsters, forent)` (DIFF-7.1): hits nothing; writes the nine trace
    /// globals with `trace_endpos` a copy of PARM1.
    fn b_traceline(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let _v1 = read_parm_vector(context, PARM0)?;
        let v2 = read_parm_vector(context, PARM1)?;
        let _nomonsters = read_parm_float(context, PARM2)?;
        // forent is read with the G_EDICT check (BUILTIN-2.9), though the mock ignores it.
        let _forent = read_parm_edict(context, PARM3)?;
        write_system_global_float(context, SysGlobal::TraceAllsolid, 0.0)?;
        write_system_global_float(context, SysGlobal::TraceStartsolid, 0.0)?;
        write_system_global_float(context, SysGlobal::TraceFraction, 1.0)?;
        write_system_vector(context, SysGlobal::TraceEndpos, v2)?;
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

    /// `pointcontents(v)` (DIFF-7.2): returns -1 (`CONTENTS_EMPTY`).
    fn b_pointcontents(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let _v = read_parm_vector(context, PARM0)?;
        write_return_float(context, -1.0)
    }

    /// `checkbottom(e)` (DIFF-7.4): returns 1.
    fn b_checkbottom(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let _e = read_parm_edictnum(context, PARM0)?;
        write_return_float(context, 1.0)
    }

    /// `aim(e, speed)` (DIFF-7.4): returns a copy of `v_forward`.
    fn b_aim(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let _e = read_parm_edictnum(context, PARM0)?;
        let _speed = read_parm_float(context, PARM1)?;
        let v_forward = read_system_vector(context, SysGlobal::VForward)?;
        write_return_vector(context, v_forward)
    }

    /// `checkclient()` (DIFF-7.3): chooses the next qualifying client, with no PVS; does not
    /// read `self`.
    fn b_checkclient(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let maxclients = context.machine().edicts().maxclients();
        let clock = self.engine.clock;
        // DIFF-7.3: reconsider when at least 0.1 seconds have passed since the last choice.
        if clock - self.engine.checkclient.last_check_time >= BUILTIN_CHECKCLIENT_INTERVAL {
            let chosen = self.pick_client(context, maxclients)?;
            self.engine.checkclient.last_check = chosen;
            self.engine.checkclient.last_check_time = clock;
        }
        let chosen = self.engine.checkclient.last_check;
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
        let check = self.engine.checkclient.last_check.clamp(1, max_i32);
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
        self.link_edict(context, self_num)?;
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
        self.step_self(context, self_num, yaw, dist)?;
        self.link_edict(context, self_num)?;
        write_return_float(context, 1.0)
    }

    /// `ChangeYaw()` (BUILTIN-15.4): turns `self`'s yaw toward `ideal_yaw` by at most
    /// `yaw_speed`.
    fn b_changeyaw(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let self_num = checked_self(context)?;
        self.change_yaw(context, self_num)
    }

    /// `movetogoal(step)` (DIFF-7.8): turns `self` as `ChangeYaw`, steps when within 45 degrees
    /// of `ideal_yaw`, links; writes 0 to RETURN only when `self` cannot move.
    fn b_movetogoal(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let step = read_parm_float(context, PARM0)?;
        let self_num = checked_self(context)?;
        if !can_move(context, self_num)? {
            return write_return_float(context, 0.0);
        }
        self.change_yaw(context, self_num)?;
        let yaw = read_field_float(context, self_num, SysField::IdealYaw)?;
        let angles_y = read_field_vector(context, self_num, SysField::Angles)?[1];
        // DIFF-7.8: step only when angles_y - ideal_yaw is not strictly between 45 and 315.
        let delta = angles_y - yaw;
        if !(delta > 45.0 && delta < 315.0) {
            self.step_self(context, self_num, yaw, step)?;
        }
        self.link_edict(context, self_num)
        // DIFF-7.8: writes nothing to RETURN.
    }

    /// The step of DIFF-7.6 along yaw `a` by distance `d`, writing `origin_x` and `origin_y`.
    ///
    /// id's `PF_walkmove`/`movetogoal` keeps the yaw in a `float` (`yaw = yaw*M_PI*2 / 360`),
    /// so the double product is rounded to f32 before `cos`/`sin` (DIFF-7.6). `double_to_float`
    /// does that `(f32)(...)` round; the promotion back to double for the library call is exact.
    fn step_self(
        &mut self,
        context: &mut Context<'_, '_>,
        number: EdictNumber,
        a: f32,
        d: f32,
    ) -> Result<(), BuiltinError> {
        let y = f64::from(double_to_float(
            f64::from(a) * core::f64::consts::PI * 2.0 / 360.0,
        ));
        let move_x = double_to_float(y.cos() * f64::from(d));
        let move_y = double_to_float(y.sin() * f64::from(d));
        let origin = read_field_vector(context, number, SysField::Origin)?;
        let new = [origin[0] + move_x, origin[1] + move_y, origin[2]];
        write_field_vector(context, number, SysField::Origin, new)
    }

    /// The `ChangeYaw` turn of BUILTIN-15.4 on edict `number`.
    fn change_yaw(
        &mut self,
        context: &mut Context<'_, '_>,
        number: EdictNumber,
    ) -> Result<(), BuiltinError> {
        let angles_y = read_field_vector(context, number, SysField::Angles)?[1];
        let ideal = read_field_float(context, number, SysField::IdealYaw)?;
        let yaw_speed = read_field_float(context, number, SysField::YawSpeed)?;
        let current = math::anglemod(angles_y);
        #[expect(
            clippy::float_cmp,
            reason = "spec BUILTIN-15.4: exact IEEE comparison of current and ideal_yaw"
        )]
        if current == ideal {
            return Ok(());
        }
        let mut mv = ideal - current;
        // id tests `ideal_yaw > current` before each wrap; with the two unequal, that is
        // `mv > 0`, so only `mv >= 180` can take 360 off and only `mv <= -180` can add it.
        if mv >= 180.0 {
            mv -= 360.0;
        } else if mv <= -180.0 {
            mv += 360.0;
        }
        // id's `if (move > speed) move = speed` and `if (move < -speed) move = -speed`. A NaN
        // move fails both of id's tests and is left as it is.
        if mv > 0.0 {
            mv = mv.min(yaw_speed);
        } else if !mv.is_nan() {
            mv = mv.max(-yaw_speed);
        }
        let new_y = math::anglemod(current + mv);
        let mut angles = read_field_vector(context, number, SysField::Angles)?;
        if let Some(cell) = angles.get_mut(1) {
            *cell = new_y;
        }
        write_field_vector(context, number, SysField::Angles, angles)
    }

    /// `error(s)` (BUILTIN-16.1): a host error carrying the joined text (DIFF-8.2).
    fn b_error(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let text = self.engine.var_string(context, 0)?;
        Err(BuiltinError::Host(
            String::from_utf8_lossy(&text).into_owned(),
        ))
    }

    /// `objerror(s)` (BUILTIN-16.2): frees `self`, then a host error with the joined text.
    fn b_objerror(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let text = self.engine.var_string(context, 0)?;
        if let Ok(self_num) = checked_self(context) {
            let now = self.engine.clock;
            context.machine().edicts_mut().free(self_num, now);
        }
        Err(BuiltinError::Host(
            String::from_utf8_lossy(&text).into_owned(),
        ))
    }
}

impl Builtins for MockBuiltins {
    fn call(&mut self, number: u32, context: &mut Context<'_, '_>) -> Result<(), RunError> {
        match self.dispatch(number, context) {
            Ok(()) => Ok(()),
            Err(error) => Err(to_run_error(context, error)),
        }
    }

    /// The engine profile's builtin numbers (VM-14.7, BUILTIN-18.1).
    fn limit(&self, game: qc_progs::Game) -> Option<u32> {
        self.engine.profile.builtin_limit(game)
    }

    /// The text of the engine-allocated string `value` the mock holds, or `None` (EDICT-13.1,
    /// EDICT-13.3). The mock keeps engine strings by their negative value (`mapname`,
    /// `netname`, the world's `model`, the `ftos`/`vtos` buffer); the VM's string opcodes
    /// resolve a value outside the string table through this (VM-7.3, PROGS-11.6).
    fn engine_string(&self, value: i32) -> Option<&[u8]> {
        self.engine.strings.text(value)
    }

    /// The mock's `rand()`, the draw `random` takes (DIFF-6.2), for Hexen II's `RAND` opcodes
    /// (H2-3.7).
    fn rand(&mut self) -> Option<u32> {
        Some(self.engine.rng.next_rand())
    }
}

// ===== class pure: math and strings (BUILTIN-6, BUILTIN-7) =====

// ===== argument reading, checks and result writing (BUILTIN-2, PROGS-18) =====

/// Reads parameter `n`'s slot (`OFS_PARM0` + 3n), bounds-checked (VM-1.4).
fn read_parm(context: &mut Context<'_, '_>, n: u16) -> Result<Slot, BuiltinError> {
    let slot = parm_slot(n)?;
    context
        .machine()
        .global(slot)
        .map_err(|_| BuiltinError::from(RuntimeError::ParameterOutOfRange))
}

/// Reads parameter `n` as a float.
fn read_parm_float(context: &mut Context<'_, '_>, n: u16) -> Result<f32, BuiltinError> {
    Ok(read_parm(context, n)?.as_f32())
}

/// Reads parameter `n` as an integer, id's `G_FLOAT` then `(int)` (BUILTIN-2.1, BUILTIN-2.2).
fn read_parm_int(context: &mut Context<'_, '_>, n: u16) -> Result<i32, BuiltinError> {
    Ok(float_to_int(read_parm_float(context, n)?))
}

/// Reads parameter `n` as a vector from its three slots, bounds-checked (VM-1.4).
fn read_parm_vector(context: &mut Context<'_, '_>, n: u16) -> Result<[f32; 3], BuiltinError> {
    let slot = parm_slot(n)?;
    let slots = context
        .machine()
        .global3(slot)
        .map_err(|_| BuiltinError::from(RuntimeError::ParameterOutOfRange))?;
    Ok(slots.map(Slot::as_f32))
}

/// Reads the raw bits of parameter `n`, for an entity, string or field value.
fn read_parm_raw(context: &mut Context<'_, '_>, n: u16) -> Result<i32, BuiltinError> {
    Ok(read_parm(context, n)?.as_i32())
}

/// The runtime error for an entity value that names no edict (BUILTIN-2.7, DIFF-6.6).
fn invalid_entity() -> BuiltinError {
    BuiltinError::from(RuntimeError::InvalidEntity)
}

/// The runtime error for a string value that is neither in the table nor an engine string
/// (BUILTIN-2.5, DIFF-6.6).
fn invalid_string() -> BuiltinError {
    BuiltinError::from(RuntimeError::InvalidString)
}

/// The runtime error for a field index outside the progs' fields (BUILTIN-8.3, DIFF-6.6).
fn invalid_field() -> BuiltinError {
    BuiltinError::from(RuntimeError::InvalidField)
}

/// The fatal error `NUM_FOR_EDICT: bad pointer` for an entity at or above `num_edicts`
/// (BUILTIN-2.4).
fn num_for_edict_bad() -> BuiltinError {
    BuiltinError::from(FatalError::BadPointer)
}

/// Checks an entity value as `G_EDICT`/`PROG_TO_EDICT` do (BUILTIN-2.7): a value that names no
/// edict (EDICT-1.9) is `invalid entity`; a value that names one is returned as its number.
///
/// Unlike [`entity_num_for`] this accepts an edict at or above `num_edicts` and a free one
/// (BUILTIN-2.7).
fn checked_edict(context: &mut Context<'_, '_>, value: i32) -> Result<EdictNumber, BuiltinError> {
    let edict_size = context.machine().edicts().layout().edict_size();
    EntityRef::from_bits(value)
        .number(edict_size)
        .and_then(EdictNumber::from_i32)
        .ok_or_else(invalid_entity)
}

/// A C string's bytes: `text` up to its first zero.
fn cstr(text: &[u8]) -> &[u8] {
    text.split(|&b| b == 0).next().unwrap_or_default()
}

/// Reads entity parameter `n` with the `G_EDICT` check (BUILTIN-2.7).
fn read_parm_edict(context: &mut Context<'_, '_>, n: u16) -> Result<EdictNumber, BuiltinError> {
    let value = read_parm_raw(context, n)?;
    checked_edict(context, value)
}

/// Turns an entity value into its number as `G_EDICTNUM`/`NUM_FOR_EDICT` do (BUILTIN-2.4,
/// BUILTIN-2.9): the `G_EDICT` check first (`invalid entity`), then `NUM_FOR_EDICT` (the fatal
/// error when the number is at or above `num_edicts`).
fn entity_num_for(context: &mut Context<'_, '_>, value: i32) -> Result<EdictNumber, BuiltinError> {
    let number = checked_edict(context, value)?;
    if number.index() >= context.machine().edicts().num_edicts() {
        return Err(num_for_edict_bad());
    }
    Ok(number)
}

/// Reads entity parameter `n` with the `G_EDICTNUM` check (BUILTIN-2.4).
fn read_parm_edictnum(context: &mut Context<'_, '_>, n: u16) -> Result<EdictNumber, BuiltinError> {
    let value = read_parm_raw(context, n)?;
    entity_num_for(context, value)
}

impl MockEngine {
    /// Resolves a string value to its text bytes, with the string check (BUILTIN-2.5, BUILTIN-2.8).
    ///
    /// Valid when it is 0 to `numstrings - 1` (a string-table offset, PROGS-11.3) or exactly an
    /// engine-made string's value (EDICT-13.1); every other value is `invalid string`.
    fn resolve_string(
        &self,
        context: &Context<'_, '_>,
        value: i32,
    ) -> Result<Vec<u8>, BuiltinError> {
        if value >= 0 {
            // A string-table offset (BUILTIN-2.8): read up to its NUL (PROGS-11.1).
            return context
                .progs()
                .string(value)
                .map(<[u8]>::to_vec)
                .ok_or_else(invalid_string);
        }
        // A negative value is an engine-made string in the mock (EDICT-13.3).
        self.strings
            .text(value)
            .map(<[u8]>::to_vec)
            .ok_or_else(invalid_string)
    }

    /// Reads string parameter `n` as its text, with the string check (BUILTIN-2.5, BUILTIN-2.8).
    fn read_parm_string(
        &self,
        context: &mut Context<'_, '_>,
        n: u16,
    ) -> Result<Vec<u8>, BuiltinError> {
        let value = read_parm_raw(context, n)?;
        self.resolve_string(context, value)
    }

    /// The joined text of every string parameter from `first` to the last the call supplied
    /// (BUILTIN-7.3); each is checked (BUILTIN-2.5). Argument count decides how many (VM-14.1).
    fn joined_string(
        &self,
        context: &mut Context<'_, '_>,
        first: u16,
    ) -> Result<Vec<u8>, BuiltinError> {
        let argc = context.machine().argc();
        let mut text = Vec::new();
        let last = u16::try_from(argc).unwrap_or(u16::MAX);
        for n in first..last {
            let value = read_parm_raw(context, n)?;
            let part = self.resolve_string(context, value)?;
            text.extend_from_slice(&part);
        }
        Ok(text)
    }

    /// [`joined_string`] as `PF_VarString` makes it for the six builtins that read their text
    /// with it, `bprint`, `sprint`, `centerprint`, `dprint`, `error` and `objerror`: with a
    /// localization loaded, localized and formatted (RRE-1.9); with none, as it is (RRE-1.6).
    fn var_string(
        &self,
        context: &mut Context<'_, '_>,
        first: u16,
    ) -> Result<Vec<u8>, BuiltinError> {
        if self.localization.is_empty() {
            return self.joined_string(context, first);
        }
        let argc = context.machine().argc();
        let last = u16::try_from(argc).unwrap_or(u16::MAX);
        let mut parms = Vec::new();
        for n in first..last {
            let value = read_parm_raw(context, n)?;
            parms.push(self.resolve_string(context, value)?);
        }
        Ok(self.localization.pf_var_string(&parms))
    }
}

/// A field value's slot, checked to be a field slot of the progs (BUILTIN-8.3): `invalid
/// field` outside 0 to `entityfields - 1`.
fn checked_field(context: &mut Context<'_, '_>, value: i32) -> Result<usize, BuiltinError> {
    let fields = context.machine().edicts().layout().entityfields();
    match usize::try_from(value) {
        Ok(slot) if slot < fields => Ok(slot),
        _ => Err(invalid_field()),
    }
}

/// Writes a result to `OFS_RETURN` (BUILTIN-1.4, PROGS-18).
fn write_return(context: &mut Context<'_, '_>, value: Slot) -> Result<(), BuiltinError> {
    context
        .machine()
        .set_global(i32::from(PROGS_OFS_RETURN), value)
        .map_err(|_| BuiltinError::from(RuntimeError::ReturnOutOfRange))
}

/// Writes a float result to `OFS_RETURN`.
fn write_return_float(context: &mut Context<'_, '_>, value: f32) -> Result<(), BuiltinError> {
    write_return(context, Slot::from_f32(value))
}

/// Writes an integer-valued result (an entity, string or field value) to `OFS_RETURN`.
fn write_return_int(context: &mut Context<'_, '_>, value: i32) -> Result<(), BuiltinError> {
    write_return(context, Slot::from_i32(value))
}

/// Writes a string value to `OFS_RETURN` (BUILTIN-7.4, BUILTIN-10.2).
fn write_return_string(context: &mut Context<'_, '_>, value: i32) -> Result<(), BuiltinError> {
    write_return_int(context, value)
}

/// Writes an entity value (the edict's value) to `OFS_RETURN`.
fn write_return_edict(context: &mut Context<'_, '_>, number: i32) -> Result<(), BuiltinError> {
    let value = context
        .machine()
        .edicts()
        .edict_num(number)
        .map_err(|_| invalid_entity())?;
    write_return(context, Slot::from(value))
}

/// Writes a vector result to `OFS_RETURN` (BUILTIN-1.4, PROGS-18).
fn write_return_vector(context: &mut Context<'_, '_>, value: [f32; 3]) -> Result<(), BuiltinError> {
    context
        .machine()
        .set_global3(i32::from(PROGS_OFS_RETURN), value.map(Slot::from_f32))
        .map_err(|_| BuiltinError::from(RuntimeError::ReturnOutOfRange))
}

/// Writes vector parameter `n` (`OFS_PARM0 + 3n`), as a builtin writes through `G_VECTOR`.
fn write_parm_vector(
    context: &mut Context<'_, '_>,
    n: u16,
    value: [f32; 3],
) -> Result<(), BuiltinError> {
    let slot = ofs_parm(n).ok_or(BuiltinError::Runtime(RuntimeError::ParameterOutOfRange))?;
    context
        .machine()
        .set_global3(i32::from(slot), value.map(Slot::from_f32))
        .map_err(|_| BuiltinError::from(RuntimeError::ParameterOutOfRange))
}

/// The slot of system global `global` in the loaded progs' game, Quake's own for Quake
/// (QW-1.5).
fn system_global_ofs(
    context: &mut Context<'_, '_>,
    global: SysGlobal,
) -> Result<i32, BuiltinError> {
    context
        .machine()
        .edicts()
        .layout()
        .system_defs()
        .global_slot(global)
        .and_then(|slot| i32::try_from(slot).ok())
        .ok_or_else(|| BuiltinError::from(RuntimeError::NoSystemGlobal(global)))
}

/// The slot of system field `field` in the loaded progs' game, Quake's own for Quake
/// (QW-1.5).
fn system_field_slot(
    context: &mut Context<'_, '_>,
    field: SysField,
) -> Result<usize, BuiltinError> {
    context
        .machine()
        .edicts()
        .layout()
        .system_defs()
        .field_slot(field)
        .ok_or_else(|| BuiltinError::from(RuntimeError::NoField(field)))
}

/// Reads system global `global`.
fn read_system_global(
    context: &mut Context<'_, '_>,
    global: SysGlobal,
) -> Result<Slot, BuiltinError> {
    let ofs = system_global_ofs(context, global)?;
    context
        .machine()
        .global(ofs)
        .map_err(|_| BuiltinError::from(RuntimeError::NoSystemGlobal(global)))
}

/// Writes system global `global`.
fn write_system_global(
    context: &mut Context<'_, '_>,
    global: SysGlobal,
    value: Slot,
) -> Result<(), BuiltinError> {
    let ofs = system_global_ofs(context, global)?;
    context
        .machine()
        .set_global(ofs, value)
        .map_err(|_| BuiltinError::from(RuntimeError::NoSystemGlobal(global)))
}

/// Writes a float to system global `global`.
fn write_system_global_float(
    context: &mut Context<'_, '_>,
    global: SysGlobal,
    value: f32,
) -> Result<(), BuiltinError> {
    write_system_global(context, global, Slot::from_f32(value))
}

/// The entity value in system global `global` (`self`, `msg_entity`).
fn read_system_global_entity(
    context: &mut Context<'_, '_>,
    global: SysGlobal,
) -> Result<i32, BuiltinError> {
    Ok(read_system_global(context, global)?.as_i32())
}

/// Reads vector system global `global` (`v_forward`).
fn read_system_vector(
    context: &mut Context<'_, '_>,
    global: SysGlobal,
) -> Result<[f32; 3], BuiltinError> {
    let ofs = system_global_ofs(context, global)?;
    let slots = context
        .machine()
        .global3(ofs)
        .map_err(|_| BuiltinError::from(RuntimeError::NoSystemGlobal(global)))?;
    Ok(slots.map(Slot::as_f32))
}

/// Writes vector system global `global` (`v_forward`, `v_right`, `v_up`) (BUILTIN-6.1).
/// `v_forward`, `v_right` and `v_up`, which `makevectors` leaves (H2-4.2).
fn read_axes(context: &mut Context<'_, '_>) -> Result<hexen2_math::Axes, BuiltinError> {
    Ok(hexen2_math::Axes {
        forward: read_system_vector(context, SysGlobal::VForward)?,
        right: read_system_vector(context, SysGlobal::VRight)?,
        up: read_system_vector(context, SysGlobal::VUp)?,
    })
}

fn write_system_vector(
    context: &mut Context<'_, '_>,
    global: SysGlobal,
    value: [f32; 3],
) -> Result<(), BuiltinError> {
    let ofs = system_global_ofs(context, global)?;
    context
        .machine()
        .set_global3(ofs, value.map(Slot::from_f32))
        .map_err(|_| BuiltinError::from(RuntimeError::NoSystemGlobal(global)))
}

/// Reads scalar field `field` of edict `number`.
fn read_field(
    context: &mut Context<'_, '_>,
    number: EdictNumber,
    field: SysField,
) -> Result<Slot, BuiltinError> {
    let slot = system_field_slot(context, field)?;
    context
        .machine()
        .edicts()
        .field(number, slot)
        .ok_or_else(|| BuiltinError::from(RuntimeError::NoField(field)))
}

/// Reads float field `field` of edict `number`.
fn read_field_float(
    context: &mut Context<'_, '_>,
    number: EdictNumber,
    field: SysField,
) -> Result<f32, BuiltinError> {
    Ok(read_field(context, number, field)?.as_f32())
}

/// Reads vector field `field` of edict `number`: all three slots, or the error.
fn read_field_vector(
    context: &mut Context<'_, '_>,
    number: EdictNumber,
    field: SysField,
) -> Result<[f32; 3], BuiltinError> {
    let slot = system_field_slot(context, field)?;
    let edicts = context.machine().edicts();
    let mut value = [0.0; 3];
    for (offset, cell) in value.iter_mut().enumerate() {
        *cell = slot
            .checked_add(offset)
            .and_then(|s| edicts.field(number, s))
            .ok_or_else(|| BuiltinError::from(RuntimeError::NoVectorField(field)))?
            .as_f32();
    }
    Ok(value)
}

/// Writes scalar field `field` of edict `number`.
fn write_field(
    context: &mut Context<'_, '_>,
    number: EdictNumber,
    field: SysField,
    value: Slot,
) -> Result<(), BuiltinError> {
    let slot = system_field_slot(context, field)?;
    context
        .machine()
        .edicts_mut()
        .set_field(number, slot, value)
        .map_err(|_| BuiltinError::from(RuntimeError::NoField(field)))
}

/// Writes float field `field` of edict `number`.
fn write_field_float(
    context: &mut Context<'_, '_>,
    number: EdictNumber,
    field: SysField,
    value: f32,
) -> Result<(), BuiltinError> {
    write_field(context, number, field, Slot::from_f32(value))
}

/// Writes an integer-valued field (a string or entity value) of edict `number`.
fn write_field_int(
    context: &mut Context<'_, '_>,
    number: EdictNumber,
    field: SysField,
    value: i32,
) -> Result<(), BuiltinError> {
    write_field(context, number, field, Slot::from_i32(value))
}

/// Writes vector field `field` of edict `number`: each slot that exists is written, and a
/// missing one is the error once all three are tried.
fn write_field_vector(
    context: &mut Context<'_, '_>,
    number: EdictNumber,
    field: SysField,
    value: [f32; 3],
) -> Result<(), BuiltinError> {
    let slot = system_field_slot(context, field)?;
    let edicts = context.machine().edicts_mut();
    let mut written = true;
    for (offset, component) in value.into_iter().enumerate() {
        written &= slot.checked_add(offset).is_some_and(|s| {
            edicts
                .set_field(number, s, Slot::from_f32(component))
                .is_ok()
        });
    }
    if written {
        Ok(())
    } else {
        Err(BuiltinError::from(RuntimeError::NoVectorField(field)))
    }
}

/// The global slot of parameter `n`, id's `OFS_PARM0 + 3n` (PROGS-18.1).
fn parm_slot(n: u16) -> Result<i32, BuiltinError> {
    let offset =
        ofs_parm(n).ok_or_else(|| BuiltinError::from(RuntimeError::NoParameter { number: n }))?;
    Ok(i32::from(offset))
}

/// Turns a [`BuiltinError`] into the [`RunError`] the VM carries (BUILTIN-3, DIFF-8.2).
///
/// Each kind keeps its class, with its verbatim message (the trace compares the bytes, DIFF-6.6,
/// DIFF-8.2): a runtime error, and an engine-only builtin (BUILTIN-4.4), become
/// [`ErrorKind::Builtin`], which resets the call depth (BUILTIN-3.1, VM-19.1); a host error
/// becomes [`ErrorKind::Host`], which keeps it (BUILTIN-3.2, DIFF-8.4); a fatal error becomes
/// [`ErrorKind::Fatal`], after which a host runs no shutdown (BUILTIN-3.3, DIFF-8.6).
/// The name of the function the current `CALL` statement called, as vkQuake's `PF_Fixme` reads
/// it (BUILTIN-18.2): the function in the global the statement's first operand names; empty
/// when there is none.
fn called_name(context: &Context<'_, '_>) -> String {
    let machine = context.machine_view();
    let progs = context.progs();
    let name = progs
        .statements()
        .get(usize::try_from(machine.current_statement()).unwrap_or(usize::MAX))
        .and_then(|statement| machine.global(statement.a).ok())
        .and_then(|function| usize::try_from(function.as_i32()).ok())
        .and_then(|index| progs.functions().get(index))
        .and_then(|function| progs.string(function.s_name));
    String::from_utf8_lossy(name.unwrap_or_default()).into_owned()
}

fn to_run_error(context: &Context<'_, '_>, error: BuiltinError) -> RunError {
    let kind = match error {
        BuiltinError::Host(message) => ErrorKind::Host { message },
        BuiltinError::Fatal(fatal) => ErrorKind::Fatal {
            message: fatal.to_string(),
        },
        BuiltinError::Runtime(runtime) => ErrorKind::Builtin {
            message: runtime.to_string(),
        },
        BuiltinError::Nested(error) => return error,
    };
    context.run_error(kind)
}

// ===== class pure: entities (BUILTIN-8) =====

/// The per-axis delta `findradius` measures (BUILTIN-8.5): `org - (origin + (mins+maxs)*0.5)`,
/// with `mins + maxs` in f32 and the rest in double, rounded to f32.
fn radius_delta(org: [f32; 3], origin: [f32; 3], mins: [f32; 3], maxs: [f32; 3]) -> [f32; 3] {
    let delta = |o: f32, orig: f32, mn: f32, mx: f32| {
        let half = mn + mx; // f32 sum (BUILTIN-8.5)
        double_to_float(f64::from(o) - (f64::from(orig) + f64::from(half) * 0.5))
    };
    [
        delta(org[0], origin[0], mins[0], maxs[0]),
        delta(org[1], origin[1], mins[1], maxs[1]),
        delta(org[2], origin[2], mins[2], maxs[2]),
    ]
}

// ===== class state: placing entities (BUILTIN-9) =====

/// `FL_ITEM`, which widens the link box by 15 on x and y (EDICT-12.2).
const BUILTIN_FL_ITEM: i32 = 256;

// ===== class state: precaching (BUILTIN-10) =====

// ===== class output: printing, commands and settings (BUILTIN-11) =====

// ===== vkQuake's extension builtins (BUILTIN-18) =====

/// A C string's bytes before its first NUL.
fn c_str(text: &[u8]) -> &[u8] {
    text.split(|&b| b == 0).next().unwrap_or_default()
}

/// Which end of a token `argv_start_index` and `argv_end_index` name (BUILTIN-18.23).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Edge {
    /// The byte it starts at.
    Start,
    /// The byte after it.
    End,
}

/// A token count as `G_FLOAT` holds it: at most 64, exact.
fn f32_of_count(count: usize) -> f32 {
    int_to_float(i32::try_from(count).unwrap_or(i32::MAX))
}

/// The case `strtolower` and `strtoupper` give (BUILTIN-18.16).
#[derive(Clone, Copy)]
enum Case {
    Lower,
    Upper,
}

/// Which of `min` and `max` (BUILTIN-18.15).
#[derive(Clone, Copy)]
enum Extreme {
    Min,
    Max,
}

/// A call's parameters as `sprintf` reads them (BUILTIN-18.8).
struct ParmArgs<'c, 'm, 'p, 'e> {
    context: &'c mut Context<'m, 'p>,
    engine: &'e MockEngine,
}

impl printf::Args for ParmArgs<'_, '_, '_, '_> {
    fn count(&self) -> usize {
        self.context.machine_view().argc()
    }

    fn word(&self, arg: usize, offset: usize) -> u32 {
        let slot = arg
            .checked_mul(qc_types::PROGS_VECTOR_SLOTS)
            .and_then(|n| n.checked_add(usize::from(qc_types::PROGS_OFS_PARM0)))
            .and_then(|n| n.checked_add(offset))
            .and_then(|n| i32::try_from(n).ok())
            .unwrap_or(i32::MAX);
        self.context
            .machine_view()
            .global(slot)
            .map_or(0, Slot::bits)
    }

    fn string(&mut self, arg: usize) -> Result<Vec<u8>, BuiltinError> {
        let n = u16::try_from(arg)
            .map_err(|_| BuiltinError::from(RuntimeError::ParameterOutOfRange))?;
        self.engine.read_parm_string(self.context, n)
    }
}

/// [`STRINGTEMP_TEXT`] for `substring`'s `int` arithmetic.
const STRINGTEMP_TEXT_I32: i32 = 1023;
/// `clienttype`'s value for an edict that is no client slot (BUILTIN-18.20).
const CLIENTTYPE_NONE: f32 = 3.0;
/// `sound`'s volume, `volume * 255`, its attenuation's most and its channels (BUILTIN-12.3).
const VOLUME_SCALE: f32 = 255.0;
const MAX_ATTENUATION: f32 = 4.0;
const MAX_CHANNEL: i32 = 255;
/// `SV_StartSound`'s `if (volume < 0 || volume > 255)` (BUILTIN-12.1, QW-3.8).
const SOUND_MAX_VOLUME: i32 = 255;
/// QuakeWorld's `MULTICAST_PVS_R`, the last multicast kind (QW-3.10).
const QW_MULTICAST_PVS_R: i32 = 5;

/// What a QuakeWorld `Write*` builtin reads as its value (QW-3.10).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WriteValue {
    /// A float: byte, char, short, long, coord or angle.
    Float,
    /// A string, written with its NUL.
    String,
    /// An edict, through `G_EDICTNUM`.
    Entity,
}

/// QuakeWorld's `SV_StartSound`'s `if (channel < 0 || channel > 15)` (QW-3.8).
const QW_MAX_CHANNEL: i32 = 15;
/// QuakeWorld's `PF_setmodel`'s `if (m[0] == '*')`: an inline model's name (QW-3.6).
pub const INLINE_MODEL_PREFIX: u8 = b'*';
/// The bytes `WriteLong` puts in a message, `MSG_WriteLong`'s 32 bits (BUILTIN-13.2).
const LONG_BYTES: usize = 4;
/// A builtin's parameters, `OFS_PARM0` to `OFS_PARM5`, by number (PROGS-18.1).
const PARM0: u16 = 0;
const PARM1: u16 = 1;
const PARM2: u16 = 2;
const PARM3: u16 = 3;
const PARM4: u16 = 4;
const PARM5: u16 = 5;

/// vkQuake's `qcextensions`, every one supported by its server's default protocol (RMQ with
/// `PEXT2_REPLACEMENTDELTAS`) and `r_fteparticles` 1 (BUILTIN-18.14).
const VKQUAKE_EXTENSIONS: [&str; 71] = [
    "DP_CON_SET",
    "DP_CON_SETA",
    "DP_CSQC_QUERYRENDERENTITY",
    "DP_ENT_ALPHA",
    "DP_ENT_COLORMOD",
    "DP_ENT_SCALE",
    "DP_ENT_TRAILEFFECTNUM",
    "DP_QC_ASINACOSATANATAN2TAN",
    "DP_QC_COPYENTITY",
    "DP_QC_CRC16",
    "DP_QC_CVAR_DEFSTRING",
    "DP_QC_CVAR_STRING",
    "DP_QC_CVAR_TYPE",
    "DP_QC_EDICT_NUM",
    "DP_QC_ENTITYDATA",
    "DP_QC_ETOS",
    "DP_QC_FINDCHAIN",
    "DP_QC_FINDCHAINFLAGS",
    "DP_QC_FINDCHAINFLOAT",
    "DP_QC_FINDFLAGS",
    "DP_QC_FINDFLOAT",
    "DP_QC_GETLIGHT",
    "DP_QC_GETSURFACE",
    "DP_QC_GETSURFACETRIANGLE",
    "DP_QC_GETSURFACEPOINTATTRIBUTE",
    "DP_QC_MINMAXBOUND",
    "DP_QC_MULTIPLETEMPSTRINGS",
    "DP_QC_RANDOMVEC",
    "DP_QC_SINCOSSQRTPOW",
    "DP_QC_SPRINTF",
    "DP_QC_STRFTIME",
    "DP_QC_STRING_CASE_FUNCTIONS",
    "DP_QC_STRINGBUFFERS",
    "DP_QC_STRINGCOLORFUNCTIONS",
    "DP_QC_STRREPLACE",
    "DP_QC_TOKENIZEBYSEPARATOR",
    "DP_QC_TRACEBOX",
    "DP_QC_TRACETOSS",
    "DP_QC_TRACE_MOVETYPES",
    "DP_QC_URI_ESCAPE",
    "DP_QC_VECTOANGLES_WITH_ROLL",
    "DP_QC_VECTORVECTORS",
    "DP_QC_WHICHPACK",
    "DP_VIEWZOOM",
    "DP_REGISTERCVAR",
    "DP_SV_BOTCLIENT",
    "DP_SV_DRAWONLYTOCLIENT",
    "DP_SV_DROPCLIENT",
    "DP_SV_NODRAWTOCLIENT",
    "DP_SV_POINTSOUND",
    "DP_SV_PRINT",
    "DP_SV_SPAWNFUNC_PREFIX",
    "DP_SV_WRITEUNTERMINATEDSTRING",
    "DP_TE_PARTICLERAIN",
    "DP_TE_PARTICLESNOW",
    "DP_TE_STANDARDEFFECTBUILTINS",
    "EXT_BITSHIFT",
    "FRIK_FILE",
    "FTE_PART_SCRIPT",
    "FTE_PART_NAMESPACES",
    "FTE_PART_NAMESPACE_EFFECTINFO",
    "FTE_QC_CHECKCOMMAND",
    "FTE_QC_CROSSPRODUCT",
    "FTE_QC_INFOKEY",
    "FTE_FORCEINFOKEY",
    "FTE_QC_INTCONV",
    "FTE_QC_MULTICAST",
    "FTE_STRINGS",
    "FTE_SV_POINTPARTICLES",
    "KRIMZON_SV_PARSECLIENTCOMMAND",
    "ZQ_QC_STRINGS",
];

/// The cvars vkQuake registers with `CVAR_SERVERINFO` (`Quake/host.c`), which `forceinfokey`
/// on the world sets (BUILTIN-18.29).
const VKQUAKE_SERVERINFO_CVARS: [&str; 4] = ["fraglimit", "timelimit", "teamplay", "noexit"];

// ===== class output: sounds, particles, lightstyles, statics (BUILTIN-12) =====

/// `MAX_DATAGRAM - 16`, the slack a sound or particle needs free (BUILTIN-12.2, BUILTIN-12.5).
const BUILTIN_DATAGRAM_SLACK: usize = 16;
/// Bytes a `sound` message occupies with both flags set (BUILTIN-12.3): svc, flags, volume,
/// attenuation, a short channel, the sound byte and three coordinates.
const BUILTIN_SOUND_MAX_BYTES: usize = 1 + 1 + 1 + 1 + 2 + 1 + 6;
/// Bytes a `particle` message occupies (BUILTIN-12.5): svc, three coords, three direction
/// chars, count and color.
const BUILTIN_PARTICLE_BYTES: usize = 1 + 6 + 3 + 1 + 1;
/// Bytes an `ambientsound` message occupies (BUILTIN-12.4): svc, three coords, index, volume,
/// attenuation.
const BUILTIN_AMBIENTSOUND_BYTES: usize = 1 + 6 + 1 + 1 + 1;
/// Bytes a `makestatic` message occupies (BUILTIN-12.8): svc, modelindex, frame, colormap,
/// skin and three (coord, angle) pairs.
const BUILTIN_MAKESTATIC_BYTES: usize = 1 + 1 + 1 + 1 + 1 + 3 * (2 + 1);
/// The bytes of vkQuake's `particle` message, and the room `SV_StartParticle` needs
/// (BUILTIN-18.41): svc, three four-byte coordinates, three direction chars, count and color.
const VKQUAKE_PARTICLE_BYTES: usize = 1 + 3 * 4 + 3 + 1 + 1;
/// vkQuake's `MULTICAST_INIT`, the multicast kind that writes the signon buffers (BUILTIN-18.40).
const MULTICAST_INIT: i32 = 8;

/// `DEFAULT_SOUND_PACKET_VOLUME` (BUILTIN-12.3).
const BUILTIN_DEFAULT_SOUND_VOLUME: i32 = 255;

/// Bytes saved from a `sound` message by the flags id omits (BUILTIN-12.3): the volume byte
/// when the volume is the default, and the attenuation byte when `atten` is 1.0.
fn sound_flag_savings(volume: i32, atten: f32) -> usize {
    let mut saved: usize = 0;
    if volume == BUILTIN_DEFAULT_SOUND_VOLUME {
        saved = saved.saturating_add(1);
    }
    #[expect(
        clippy::float_cmp,
        reason = "spec BUILTIN-12.3: flag 2 when atten is not 1.0, an exact IEEE comparison"
    )]
    if atten == 1.0 {
        saved = saved.saturating_add(1);
    }
    saved
}

// ===== class output: network messages (BUILTIN-13) =====

// ===== class world: answered by the deterministic rules of DIFF-7 =====

/// Writes `mins`, `maxs` and `size` of edict `number`, the writes `setsize` and `setmodel`
/// share (BUILTIN-9.2, BUILTIN-9.4).
fn set_size(
    context: &mut Context<'_, '_>,
    number: EdictNumber,
    min: [f32; 3],
    max: [f32; 3],
) -> Result<(), BuiltinError> {
    write_field_vector(context, number, SysField::Mins, min)?;
    write_field_vector(context, number, SysField::Maxs, max)?;
    let size = [max[0] - min[0], max[1] - min[1], max[2] - min[2]];
    write_field_vector(context, number, SysField::Size, size)
}

/// Whether edict `number` is on the ground, flying or swimming, the monsters that may move
/// (DIFF-7.6, DIFF-7.8).
fn can_move(context: &mut Context<'_, '_>, number: EdictNumber) -> Result<bool, BuiltinError> {
    let flags = float_to_int(read_field_float(context, number, SysField::Flags)?);
    Ok([BUILTIN_FL_ONGROUND, BUILTIN_FL_FLY, BUILTIN_FL_SWIM]
        .iter()
        .any(|flag| flags & flag != 0))
}

/// Reads the global `self` with the `G_EDICT` check (BUILTIN-2.9): a `self` that names no edict
/// is `invalid entity`.
fn checked_self(context: &mut Context<'_, '_>) -> Result<EdictNumber, BuiltinError> {
    let value = read_system_global_entity(context, SysGlobal::SelfEntity)?;
    checked_edict(context, value)
}

// ===== class pure: errors and debugging (BUILTIN-16) =====

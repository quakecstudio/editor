// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/pr_cmds.c, pr_builtin, PF_setmodel, PF_sound, PF_Remove, PF_findradius, PF_ftos, PF_vtos, PF_SpawnTemp, PR_GetTempString, PF_lightstyle, PF_lightstylestatic, PF_lightstylevalue, PF_dprintf, PF_dprintv, PF_setclass, PF_plaque_draw, PF_GetString, PF_AdvanceFrame, PF_RewindFrame, PF_advanceweaponframe, PF_makevectors, PF_particle2, PF_particle3, PF_particle4, PF_rain_go, PF_particleexplosion, PF_doWhiteFlash, PF_UpdateSoundPos, PF_StopSound, PF_updateInfoPlaque, PF_setpuzzlemodel, PF_precache_puzzle_model, PF_matchAngleToSlope, PF_starteffect, PF_endeffect, PF_changeyaw, PF_makestatic, PF_changelevel, PF_ambientsound, PF_precache_sound, PF_precache_sound2, PF_precache_sound3, PF_precache_sound4, PF_precache_model, PF_precache_model2, PF_precache_model3, PF_precache_model4
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/sv_main.c, SV_StartSound, SV_StopSound, SV_ModelIndex, SV_StartParticle2, SV_StartParticle3, SV_StartParticle4, SV_UpdateSoundPos

//! Hexen II's builtin table (H2-4): the numbers whose builtin is Hexen II's own, and those
//! whose builtin shares id's name but not its body, each read as uHexen2's `PF_` function
//! reads its arguments and writing what it writes to the [`EngineState`](crate::EngineState).

mod model;
mod number;
mod sound;

use model::Edition;
use sound::SoundUpdate;

use crate::dispatch::parms::cstr;
use crate::dispatch::parms::invalid_entity;
use crate::dispatch::parms::num_for_edict_bad;
use crate::dispatch::parms::write_return_edict;
use crate::dispatch::parms::write_return_int;
use qc_edict::EdictNumber;
use qc_edict::system::{H2SysField, SysField, SysGlobal};
use qc_types::Slot;
use qc_vm::Context;
use qc_vm::convert::{float_to_int, int_to_float};
use qs_units::{Bounds, Vec3};

use crate::dispatch::engine_vars::{
    checked_self, read_field, read_field_float, read_field_vector, read_system_global,
    write_field_float, write_field_int, write_field_vector, write_system_vector,
};
use crate::dispatch::parms::{
    PARM0, PARM1, read_parm_edict, read_parm_edictnum, read_parm_float, read_parm_int,
    read_parm_vector, write_return_float, write_return_string, write_return_vector,
};
use crate::dispatch::{BaseBuiltins, running_function, running_name};
use crate::engine_state::{LIMIT_MAX_DATAGRAM, MessageDest, Precache};
use crate::error::{BuiltinError, FatalError, RuntimeError};
use crate::hexen2_effects::{EffectArguments, EffectSend, H2_END_EFFECT_BYTES};
use crate::hexen2_frames::{FrameCycle, WeaponCycle};
use crate::hexen2_math;
use crate::hexen2_strings::StringsUser;
use crate::vkstrings;

/// Bytes `SV_StartParticle2` writes: the message, three coordinates, six floats, the colour
/// short, count and effect (H2-4.25).
const H2_PARTICLE2_BYTES: usize = 1 + 3 * 2 + 6 * 4 + 2 + 1 + 1;
/// `SV_StartParticle2`'s room, `MAX_DATAGRAM-36` (H2-4.25).
const H2_PARTICLE2_SLACK: usize = 36;
/// Bytes `SV_StartParticle3` writes: the message, three coordinates, three box bytes, the
/// colour short, count and effect (H2-4.25).
const H2_PARTICLE3_BYTES: usize = 1 + 3 * 2 + 3 + 2 + 1 + 1;
/// `SV_StartParticle3`'s room, `MAX_DATAGRAM-15` (H2-4.25).
const H2_PARTICLE3_SLACK: usize = 15;
/// Bytes `SV_StartParticle4` writes: the message, three coordinates, the radius byte, the
/// colour short, count and effect (H2-4.25).
const H2_PARTICLE4_BYTES: usize = 1 + 3 * 2 + 1 + 2 + 1 + 1;
/// `SV_StartParticle4`'s room, `MAX_DATAGRAM-13` (H2-4.25).
const H2_PARTICLE4_SLACK: usize = 13;
/// Bytes `rain_go` writes: `svc_raineffect`, six coordinates, two angles and two shorts
/// (H2-4.25).
const H2_RAIN_BYTES: usize = 1 + 6 * 2 + 2 + 2 * 2;
/// Bytes `particleexplosion` writes: `svc_particle_explosion`, three coordinates and three
/// shorts (H2-4.25).
const H2_EXPLOSION_BYTES: usize = 1 + 3 * 2 + 3 * 2;
/// Bytes `doWhiteFlash` writes: `svc_stufftext` and `wf\n` with its terminator (H2-4.25).
const H2_WHITE_FLASH_BYTES: usize = 1 + 4;
/// Bytes Hexen II's `makestatic` writes: `svc_spawnstatic`, the model short, frame,
/// colormap, skin, scale, drawflags and abslight, then three coordinate and angle pairs
/// (H2-4.10).
const H2_MAKESTATIC_BYTES: usize = 1 + 2 + 6 + 3 * (2 + 1);
/// `serverflags` bits `SFL_NEW_UNIT` (16) and `SFL_NEW_EPISODE` (32), which make
/// `changelevel` start a new unit (H2-4.13).
const H2_SFL_NEW_UNIT_OR_EPISODE: i32 = 48;
/// The last of `lightstylestatic`'s letters, `'z'-'a'` (H2-4.17).
const H2_STYLE_LETTERS: i32 = 25;
/// Bytes `plaque_draw` writes, `svc_plaque` and the index short (H2-6.3).
const H2_PLAQUE_BYTES: usize = 1 + 2;

impl BaseBuiltins {
    /// The builtin `number` of Hexen II's table where it is not id's (H2-4.1), or `None` where
    /// it is.
    pub(super) fn hexen2_builtin(
        &mut self,
        number: u32,
        context: &mut Context<'_, '_>,
    ) -> Option<Result<(), BuiltinError>> {
        let result = match number {
            3 => self.h2_setmodel(context),
            8 => self.h2_sound(context),
            15 => self.h2_remove(context),
            19 => self.h2_precache(context, Precache::Sound, Edition::Any),
            20 => self.h2_precache(context, Precache::Model, Edition::Any),
            22 => self.h2_findradius(context),
            26 => self.h2_ftos(context),
            27 => self.h2_vtos(context),
            35 => self.h2_lightstyle(context),
            49 => self.h2_changeyaw(context),
            69 => self.h2_makestatic(context),
            70 => self.h2_changelevel(context),
            74 => self.h2_ambientsound(context),
            75 | 102 => self.h2_precache(context, Precache::Model, Edition::Registered),
            76 | 101 => self.h2_precache(context, Precache::Sound, Edition::Registered),
            96 => self.h2_precache(context, Precache::Sound, Edition::RegisteredOrOem),
            97 => self.h2_precache(context, Precache::Model, Edition::RegisteredOrOem),
            98 | 103 => self.b_precache_file(context),
            93 => self.h2_spawn_temp(context),
            1 => self.h2_makevectors(context),
            42 => self.h2_datagram(context, H2_PARTICLE2_SLACK, H2_PARTICLE2_BYTES),
            85 => self.h2_datagram(context, H2_PARTICLE3_SLACK, H2_PARTICLE3_BYTES),
            86 => self.h2_datagram(context, H2_PARTICLE4_SLACK, H2_PARTICLE4_BYTES),
            80 => self.write_bytes(context, MessageDest::Broadcast, H2_RAIN_BYTES),
            81 => self.write_bytes(context, MessageDest::Broadcast, H2_EXPLOSION_BYTES),
            104 => self.write_bytes(context, MessageDest::All, H2_WHITE_FLASH_BYTES),
            105 => self.h2_sound_channel(context, SoundUpdate::Position),
            106 => self.h2_sound_channel(context, SoundUpdate::Stop),
            100 => self.h2_update_info_plaque(context),
            87 => self.h2_setpuzzlemodel(context),
            90 => self.h2_precache_puzzle_model(context),
            99 => self.h2_match_angle_to_slope(context),
            88 => self.h2_starteffect(context),
            89 => self.h2_endeffect(context),
            5 => self.h2_lightstylestatic(context),
            60 => read_parm_float(context, PARM1)
                .and_then(|_| self.engine.read_parm_string(context, PARM0))
                .map(|_| ()),
            64 => read_parm_vector(context, PARM1)
                .and_then(|_| self.engine.read_parm_string(context, PARM0))
                .map(|_| ()),
            66 => self.h2_setclass(context),
            71 => self.h2_lightstylevalue(context),
            79 => self.h2_plaque_draw(context),
            92 => self.h2_get_string(context),
            63 => step_frame(context, SysField::Frame, |frame, start, end| {
                let (next, cycle) = FrameCycle::advance(frame, start, end);
                (next, cycle.value())
            }),
            65 => step_frame(context, SysField::Frame, |frame, start, end| {
                let (next, cycle) = FrameCycle::rewind(frame, start, end);
                (next, cycle.value())
            }),
            83 => step_frame(context, SysField::Weaponframe, |frame, start, end| {
                let (next, cycle) = WeaponCycle::advance(frame, start, end);
                (next, cycle.value())
            }),
            _ => return self.hexen2_math_builtin(number, context),
        };
        Some(result)
    }

    /// `ChangeYaw()` (H2-4.7): id's, which also returns how far it turned.
    fn h2_changeyaw(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let number = checked_self(context)?;
        let turn = self.change_yaw(context, number)?;
        write_return_float(context, turn)
    }

    /// `updateInfoPlaque(index, mode)`, `PF_updateInfoPlaque` (H2-4.24).
    fn h2_update_info_plaque(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let index = read_parm_float(context, PARM0)?;
        let mode = read_parm_float(context, PARM1)?;
        self.engine.objectives.update(
            vkstrings::float_to_unsigned(index),
            vkstrings::float_to_unsigned(mode),
        )?;
        Ok(())
    }

    /// `endeffect(dest, slot)`, `PF_endeffect` (H2-7.4).
    fn h2_endeffect(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        read_parm_float(context, PARM0)?;
        let slot = read_parm_int(context, PARM1)?;
        if !self.engine.effects.end(slot) {
            return Ok(());
        }
        self.write_bytes(context, MessageDest::All, H2_END_EFFECT_BYTES)
    }

    /// `lightstylevalue(style)` (H2-4.18): how bright a light style is now.
    fn h2_lightstylevalue(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let style = read_parm_int(context, PARM0)?;
        let value =
            hexen2_math::lightstyle_value(&self.engine.lightstyles, style, self.engine.clock);
        write_return_float(context, value)
    }

    /// Appends `bytes` to the datagram unless it holds more than `MAX_DATAGRAM - slack`, as
    /// `SV_StartParticle2` and its like check (H2-4.12, H2-4.25).
    fn h2_datagram(
        &mut self,
        context: &mut Context<'_, '_>,
        slack: usize,
        bytes: usize,
    ) -> Result<(), BuiltinError> {
        if self.engine.buffers.unreliable > LIMIT_MAX_DATAGRAM.saturating_sub(slack) {
            return Ok(());
        }
        self.write_bytes(context, MessageDest::Broadcast, bytes)
    }

    /// `matchAngleToSlope(slope, actor)`, `PF_matchAngleToSlope` (H2-4.23).
    fn h2_match_angle_to_slope(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        let actor = read_parm_edict(context, PARM1)?;
        let angles = read_field_vector(context, actor, SysField::Angles)?;
        let slope = read_parm_vector(context, PARM0)?;
        let matched = hexen2_math::SlopeMatch::of(slope, angles);
        write_return_vector(context, matched.angles)?;
        write_system_vector(context, SysGlobal::VRight, matched.v_right)?;
        write_system_vector(context, SysGlobal::VUp, matched.v_up)?;
        let [_, yaw, _] = angles;
        write_field_vector(
            context,
            actor,
            SysField::Angles,
            [matched.pitch, yaw, matched.roll],
        )
    }

    /// `starteffect(type, ...)`, `PF_starteffect` and `SV_ParseEffect` (H2-7.2, H2-7.3): the
    /// type a byte of the float, a slot taken and returned, then the message sent.
    fn h2_starteffect(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let [kind, ..] = float_to_int(read_parm_float(context, PARM0)?).to_le_bytes();
        let mut arguments = EffectArguments::default();
        for (n, argument) in (0..).zip(&mut arguments) {
            *argument = read_parm_vector(context, n)?;
        }
        let ce_scale = self.engine.cvars.value("sv_ce_scale").unwrap_or(0.0);
        let started = self
            .engine
            .effects
            .start(kind, &arguments, self.engine.clock, ce_scale);
        let slot = match started {
            Ok((slot, _)) => slot.index(),
            Err(RuntimeError::Hexen2BadEffect { slot }) => slot,
            Err(error) => return Err(BuiltinError::from(error)),
        };
        write_return_float(context, int_to_float(i32::try_from(slot).unwrap_or(0)))?;
        match started? {
            (_, EffectSend::Reliable { bytes }) => {
                self.write_bytes(context, MessageDest::All, bytes)
            }
            (_, EffectSend::Clients) => Ok(()),
        }
    }

    /// `remove(e)`, `PF_Remove` (H2-4.3): the world and the clients are refused with a
    /// developer message, every other edict freed.
    fn h2_remove(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let number = read_parm_edictnum(context, PARM0)?;
        let refused = if number == EdictNumber::WORLD {
            Some("the world")
        } else {
            (number.index() <= context.machine().edicts().maxclients()).then_some("a client")
        };
        if let Some(refused) = refused {
            let machine = context.machine_view();
            let file = running_function(context)
                .and_then(|function| machine.string(context.progs(), function.s_file));
            let file = file.unwrap_or_default();
            let file = String::from_utf8_lossy(&file);
            self.engine.print_for_developer(format!(
                "Tried to remove {refused} at {} in {file}!\n",
                running_name(context)
            ));
            return Ok(());
        }
        let now = self.engine.clock;
        context.machine().edicts_mut().free(number, now);
        Ok(())
    }

    /// `SpawnTemp()`, `PF_SpawnTemp` (H2-5.3): a temporary edict, `ED_Alloc_Temp`'s.
    fn h2_spawn_temp(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let now = self.engine.clock;
        let number = context
            .machine()
            .edicts_mut()
            .alloc_temp(now)
            .ok_or(BuiltinError::Fatal(FatalError::NoFreeEdicts))?;
        let value = number.to_i32().ok_or_else(invalid_entity)?;
        write_return_edict(context, value)
    }

    /// `findradius(org, rad)`, `PF_findradius` (H2-4.4): the squared distance summed axis by
    /// axis in floats, an edict dropped as soon as the sum passes `rad * rad`.
    fn h2_findradius(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let org = read_parm_vector(context, PARM0)?;
        let rad = read_parm_float(context, PARM1)?;
        let rad_sq = rad * rad;
        let num_edicts = context.machine().edicts().num_edicts();
        let mut chain = 0_i32;
        for number in (1..num_edicts).map(EdictNumber::new) {
            let is_free = context.machine().edicts().is_free(number).unwrap_or(true);
            let solid = read_field_float(context, number, SysField::Solid).unwrap_or(0.0);
            if is_free || solid == 0.0 {
                continue;
            }
            let origin = read_field_vector(context, number, SysField::Origin)?;
            let mins = read_field_vector(context, number, SysField::Mins)?;
            let maxs = read_field_vector(context, number, SysField::Maxs)?;
            if !hexen2_math::within_radius(
                org,
                origin,
                Bounds::new(Vec3::from(mins), Vec3::from(maxs)),
                rad_sq,
            ) {
                continue;
            }
            let this = number.to_i32().ok_or_else(invalid_entity)?;
            let value = context
                .machine()
                .edicts()
                .edict_num(this)
                .map_err(|_| invalid_entity())?;
            write_field_int(context, number, SysField::Chain, chain)?;
            chain = value.bits();
        }
        write_return_int(context, chain)
    }

    /// `lightstyle(style, value)`, `PF_lightstyle` (H2-4.6): a style outside the array is the
    /// host error `PF_lightstyle: style = n`, after the value is read.
    fn h2_lightstyle(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let style = read_parm_int(context, PARM0)?;
        let value = self.engine.read_parm_string(context, PARM1)?;
        let index = usize::try_from(style)
            .ok()
            .filter(|&n| n < self.engine.lightstyles.len())
            .ok_or_else(|| BuiltinError::Host(format!("PF_lightstyle: style = {style}")))?;
        self.engine.set_lightstyle(index, &value);
        Ok(())
    }

    /// `lightstylestatic(style, value)`, `PF_lightstylestatic` (H2-4.17): the style set to the
    /// one letter `a` plus `value`, held from 0 to 25.
    fn h2_lightstylestatic(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let style = read_parm_int(context, PARM0)?;
        let value = read_parm_int(context, PARM1)?.clamp(0, H2_STYLE_LETTERS);
        let index = usize::try_from(style)
            .ok()
            .filter(|&n| n < self.engine.lightstyles.len())
            .ok_or_else(|| BuiltinError::Host(format!("PF_lightstylestatic: style = {style}")))?;
        let letter = u8::try_from(value)
            .ok()
            .and_then(|v| b'a'.checked_add(v))
            .unwrap_or(b'a');
        self.engine.set_lightstyle(index, &[letter]);
        Ok(())
    }

    /// `setclass(e, class)`, `PF_setclass` (H2-4.16): a client's `playerclass` set, any other
    /// edict refused with a console message.
    fn h2_setclass(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let number = read_parm_edictnum(context, PARM0)?;
        let class = read_parm_float(context, PARM1)?;
        if !context.machine().edicts().is_client(number) {
            self.engine.print("tried to change class of a non-client\n");
            return Ok(());
        }
        context
            .machine()
            .edicts_mut()
            .set_field(
                number,
                H2SysField::Playerclass.slot(),
                Slot::from_f32(class),
            )
            .map_err(|_| invalid_entity())
    }

    /// `plaque_draw(to, index)`, `PF_plaque_draw` (H2-6.3): the index checked, then the
    /// destination read, then `svc_plaque` and the index as a short.
    fn h2_plaque_draw(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let index = read_parm_int(context, PARM1)?;
        self.engine
            .host_strings
            .check(StringsUser::PlaqueDraw, index)?;
        let dest = self.write_dest(context)?;
        self.write_bytes(context, dest, H2_PLAQUE_BYTES)
    }

    /// `GetString(index)`, `PF_GetString` (H2-6.3): line `index` of `strings.txt`, from 1.
    fn h2_get_string(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let argument = read_parm_int(context, PARM0)?;
        let value = self
            .engine
            .host_strings
            .get_string(argument, &mut self.engine.strings)?;
        write_return_string(context, value)
    }

    /// `makestatic(e)`, `PF_makestatic` (H2-4.10): a model not precached sends 0, and the
    /// message carries the model as a short and Hexen II's scale, drawflags and abslight.
    fn h2_makestatic(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let number = read_parm_edictnum(context, PARM0)?;
        let model_value = read_field(context, number, SysField::Model)?.as_i32();
        let _model = self.engine.resolve_string(context, model_value)?;
        self.write_bytes(context, MessageDest::Init, H2_MAKESTATIC_BYTES)?;
        self.free_entity(context, number);
        Ok(())
    }

    /// `changelevel(s1, s2)`, `PF_changelevel` (H2-4.13): once per map, marked before the
    /// strings are read; `changelevel s1 s2` for a new unit or episode, else `changelevel2 s1
    /// s2`.
    fn h2_changelevel(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        if self.engine.changelevel_issued {
            return Ok(());
        }
        self.engine.changelevel_issued = true;
        let level = self.engine.read_parm_string(context, PARM0)?;
        let start = self.engine.read_parm_string(context, PARM1)?;
        let flags = float_to_int(read_system_global(context, SysGlobal::Serverflags)?.as_f32());
        let verb: &[u8] = if flags & H2_SFL_NEW_UNIT_OR_EPISODE != 0 {
            b"changelevel "
        } else {
            b"changelevel2 "
        };
        let mut command = verb.to_vec();
        command.extend_from_slice(cstr(&level));
        command.push(b' ');
        command.extend_from_slice(cstr(&start));
        command.push(b'\n');
        self.engine.append_command(&command);
        Ok(())
    }
}

/// `NUM_FOR_EDICT` of an entity `G_EDICT` already read: the fatal error for a number at or
/// above `num_edicts` (BUILTIN-2.4).
fn num_for_edict(context: &mut Context<'_, '_>, number: EdictNumber) -> Result<(), BuiltinError> {
    if number.index() >= context.machine().edicts().num_edicts() {
        return Err(num_for_edict_bad());
    }
    Ok(())
}

/// Steps `self`'s float `field` from the first argument toward the second by `step`, which
/// gives the new value and the float to return (H2-4.19 to H2-4.21).
fn step_frame(
    context: &mut Context<'_, '_>,
    field: SysField,
    step: impl FnOnce(f32, f32, f32) -> (f32, f32),
) -> Result<(), BuiltinError> {
    let self_num = checked_self(context)?;
    let start = read_parm_float(context, PARM0)?;
    let end = read_parm_float(context, PARM1)?;
    let frame = read_field_float(context, self_num, field)?;
    let (next, result) = step(frame, start, end);
    write_field_float(context, self_num, field, next)?;
    write_return_float(context, result)
}

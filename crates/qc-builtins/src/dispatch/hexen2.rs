// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/pr_cmds.c, pr_builtin, PF_setmodel, PF_sound, PF_Remove, PF_findradius, PF_ftos, PF_vtos, PF_SpawnTemp, PF_GetTempString, PF_lightstyle, PF_lightstylestatic, PF_lightstylevalue, PF_dprintf, PF_dprintv, PF_setclass, PF_plaque_draw, PF_GetString, PF_AdvanceFrame, PF_RewindFrame, PF_advanceweaponframe, PF_makevectors, PF_particle2, PF_particle3, PF_particle4, PF_rain_go, PF_particleexplosion, PF_doWhiteFlash, PF_UpdateSoundPos, PF_StopSound, PF_updateInfoPlaque, PF_setpuzzlemodel, PF_precache_puzzle_model, PF_matchAngleToSlope, PF_tracearea, PF_movestep, PF_starteffect, PF_endeffect, PF_changeyaw, PF_makestatic, PF_changelevel, PF_ambientsound, PF_precache_sound, PF_precache_sound2, PF_precache_sound3, PF_precache_sound4, PF_precache_model, PF_precache_model2, PF_precache_model3, PF_precache_model4
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/sv_main.c, SV_StartSound, SV_StopSound, SV_ModelIndex, SV_StartParticle2, SV_StartParticle3, SV_StartParticle4, SV_UpdateSoundPos

//! Hexen II's builtin table (H2-4): the numbers whose builtin is Hexen II's own, and those
//! whose builtin shares id's name but not its body, each read as uHexen2's `PF_` function
//! reads its arguments and writing what it writes to the [`MockEngine`] fixture.

use qc_edict::EdictNumber;
use qc_edict::system::{H2SysField, SysField, SysGlobal};
use qc_types::Slot;
use qc_vm::Context;
use qc_vm::convert::{float_to_int, int_to_float};
use qs_units::{Bounds, Vec3};

use super::MockBuiltins;
use super::{
    BUILTIN_DATAGRAM_SLACK, MAX_ATTENUATION, PARM0, PARM1, PARM2, PARM3, PARM4, PARM5,
    SOUND_MAX_VOLUME, VOLUME_SCALE, checked_self, read_field, read_field_float, read_field_vector,
    read_parm_edict, read_parm_edictnum, read_parm_float, read_parm_int, read_parm_raw,
    read_parm_vector, read_system_global, read_system_vector, sound_flag_savings,
    write_field_float, write_field_int, write_field_vector, write_return_float,
    write_return_string, write_return_vector, write_system_vector,
};
use crate::error::{BuiltinError, FatalError, Puzzle, RuntimeError};
use crate::hexen2_effects::{EffectArguments, EffectSend, H2_END_EFFECT_BYTES};
use crate::hexen2_frames::{FrameCycle, WeaponCycle};
use crate::hexen2_math;
use crate::hexen2_strings::StringsUser;
use crate::math;
use crate::mock::{LIMIT_MAX_DATAGRAM, MessageDest, Overflow, Precache};
use crate::vkstrings;

/// Bytes `SV_StopSound` writes, `svc_stopsound` and the channel short (H2-4.12).
const H2_STOPSOUND_BYTES: usize = 1 + 2;
/// The room `SV_StopSound` and `SV_UpdateSoundPos` need, `sv.datagram.cursize >
/// MAX_DATAGRAM-4` (H2-4.12, H2-4.26).
const H2_ENTITY_SOUND_SLACK: usize = 4;
/// Bytes `SV_UpdateSoundPos` writes: `svc_sound_update_pos`, the channel short and three
/// coordinates (H2-4.26).
const H2_SOUND_POS_BYTES: usize = 1 + 2 + 3 * 2;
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
/// The highest sound channel, `channel > 7` failing (H2-4.12).
const H2_MAX_CHANNEL: i32 = 7;
/// The sample whose `sound` stops the channel, compared without case (H2-4.12).
const H2_NULL_SOUND: &[u8] = b"misc/null.wav";
/// Bytes Hexen II's `ambientsound` writes under protocol 19: `svc_spawnstaticsound`, three
/// coordinates, the sound number as a short, volume and attenuation (H2-4.11).
const H2_AMBIENTSOUND_BYTES: usize = 1 + 3 * 2 + 2 + 1 + 1;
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

/// Who may run a Hexen II precache of the second, third or fourth set (H2-4.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Edition {
    /// `precache_sound` and `precache_model`: every copy.
    Any,
    /// `precache_*2` and `precache_*4`: `registered` set.
    Registered,
    /// `precache_*3`: `registered` or `oem` set.
    RegisteredOrOem,
}

impl MockBuiltins {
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
            26 => read_parm_float(context, PARM0).and_then(|f| {
                let value = self
                    .engine
                    .strings
                    .set_temp_ring(math::ftos(f).into_bytes());
                write_return_string(context, value)
            }),
            27 => read_parm_vector(context, PARM0).and_then(|v| {
                let value = self
                    .engine
                    .strings
                    .set_temp_ring(math::vtos(v).into_bytes());
                write_return_string(context, value)
            }),
            35 => self.h2_lightstyle(context),
            49 => checked_self(context)
                .and_then(|self_num| self.change_yaw(context, self_num))
                .and_then(|turn| write_return_float(context, turn)),
            69 => self.h2_makestatic(context),
            70 => self.h2_changelevel(context),
            74 => self.h2_ambientsound(context),
            75 | 102 => self.h2_precache(context, Precache::Model, Edition::Registered),
            76 | 101 => self.h2_precache(context, Precache::Sound, Edition::Registered),
            96 => self.h2_precache(context, Precache::Sound, Edition::RegisteredOrOem),
            97 => self.h2_precache(context, Precache::Model, Edition::RegisteredOrOem),
            98 | 103 => self.b_precache_file(context),
            93 => self.h2_spawn_temp(context),
            1 => read_parm_vector(context, PARM0).and_then(|ang| {
                let axes = hexen2_math::Axes::of_angles(ang);
                write_system_vector(context, SysGlobal::VForward, axes.forward)?;
                write_system_vector(context, SysGlobal::VRight, axes.right)?;
                write_system_vector(context, SysGlobal::VUp, axes.up)
            }),
            42 => self.h2_datagram(context, H2_PARTICLE2_SLACK, H2_PARTICLE2_BYTES),
            85 => self.h2_datagram(context, H2_PARTICLE3_SLACK, H2_PARTICLE3_BYTES),
            86 => self.h2_datagram(context, H2_PARTICLE4_SLACK, H2_PARTICLE4_BYTES),
            80 => self.write_bytes(context, MessageDest::Broadcast, H2_RAIN_BYTES),
            81 => self.write_bytes(context, MessageDest::Broadcast, H2_EXPLOSION_BYTES),
            104 => self.write_bytes(context, MessageDest::All, H2_WHITE_FLASH_BYTES),
            105 => self.h2_sound_channel(context, SoundUpdate::Position),
            106 => self.h2_sound_channel(context, SoundUpdate::Stop),
            100 => read_parm_float(context, PARM0).and_then(|index| {
                let mode = read_parm_float(context, PARM1)?;
                self.engine.objectives.update(
                    vkstrings::float_to_unsigned(index),
                    vkstrings::float_to_unsigned(mode),
                )?;
                Ok(())
            }),
            87 => self.h2_setpuzzlemodel(context),
            90 => self.h2_precache_puzzle_model(context),
            99 => self.h2_match_angle_to_slope(context),
            33 => h2_tracearea(context),
            88 => self.h2_starteffect(context),
            89 => read_parm_float(context, PARM0).and_then(|_| {
                let slot = read_parm_int(context, PARM1)?;
                if !self.engine.effects.end(slot) {
                    return Ok(());
                }
                self.write_bytes(context, MessageDest::All, H2_END_EFFECT_BYTES)
            }),
            82 => h2_movestep(context),
            5 => self.h2_lightstylestatic(context),
            60 => read_parm_float(context, PARM1)
                .and_then(|_| self.engine.read_parm_string(context, PARM0))
                .map(|_| ()),
            64 => read_parm_vector(context, PARM1)
                .and_then(|_| self.engine.read_parm_string(context, PARM0))
                .map(|_| ()),
            66 => self.h2_setclass(context),
            71 => read_parm_int(context, PARM0).and_then(|style| {
                let value = hexen2_math::lightstyle_value(
                    &self.engine.lightstyles,
                    style,
                    self.engine.clock,
                );
                write_return_float(context, value)
            }),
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
            84 => read_parm_float(context, PARM0)
                .and_then(|f| write_return_float(context, hexen2_math::sqrt(f))),
            91 => read_parm_vector(context, PARM0).and_then(|v| {
                let range = read_parm_vector(context, PARM1)?;
                write_return_vector(context, hexen2_math::concatv(v, range))
            }),
            94 => read_axes(context).and_then(|axes| {
                let factor = read_parm_vector(context, PARM0)?;
                write_return_vector(context, axes.v_factor(factor))
            }),
            95 => read_axes(context).and_then(|axes| {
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

    /// `setmodel(e, m)`, `PF_setmodel` (H2-4.9): id's, but a model not precached is `no
    /// precache: m` with no newline.
    fn h2_setmodel(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        self.b_setmodel(context).map_err(|error| match error {
            BuiltinError::Runtime(RuntimeError::NoPrecache { name }) => {
                BuiltinError::from(RuntimeError::Hexen2NoPrecache { name })
            }
            other => other,
        })
    }

    /// `sound(e, chan, samp, vol, atten)`, `PF_sound` and `SV_StartSound` (H2-4.12): every
    /// argument read first, `misc/null.wav` stopping the channel, the range checks host errors.
    fn h2_sound(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let entity = read_parm_edict(context, PARM0)?;
        let channel = read_parm_int(context, PARM1)?;
        let sample = self.engine.read_parm_string(context, PARM2)?;
        let volume = float_to_int(read_parm_float(context, PARM3)? * VOLUME_SCALE);
        let atten = read_parm_float(context, PARM4)?;
        if super::cstr(&sample).eq_ignore_ascii_case(H2_NULL_SOUND) {
            return self.h2_entity_sound(context, entity, H2_STOPSOUND_BYTES);
        }
        let host = |error: FatalError| BuiltinError::Host(error.to_string());
        if !(0..=SOUND_MAX_VOLUME).contains(&volume) {
            return Err(host(FatalError::SoundVolume { volume }));
        }
        if atten < 0.0 || atten > MAX_ATTENUATION {
            return Err(host(FatalError::SoundAttenuation { atten }));
        }
        if !(0..=H2_MAX_CHANNEL).contains(&channel) {
            return Err(host(FatalError::SoundChannel { channel }));
        }
        if self.engine.buffers.unreliable
            > LIMIT_MAX_DATAGRAM.saturating_sub(BUILTIN_DATAGRAM_SLACK)
        {
            return Ok(());
        }
        let name = String::from_utf8_lossy(super::cstr(&sample)).into_owned();
        // From entry 1 to MAX_SOUNDS; a sound past 255 is sent as its overflow flag and the
        // number less 256, in the same bytes.
        if self
            .engine
            .precache_index(Precache::Sound, &name)
            .filter(|&i| i >= 1)
            .is_none()
        {
            return Ok(());
        }
        num_for_edict(context, entity)?;
        let bytes =
            super::BUILTIN_SOUND_MAX_BYTES.saturating_sub(sound_flag_savings(volume, atten));
        self.write_bytes(context, MessageDest::Broadcast, bytes)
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

    /// `UpdateSoundPos(e, chan)` and `StopSound(e, chan)`, `PF_UpdateSoundPos` and
    /// `PF_StopSound` (H2-4.26): a channel outside 0 to 7 ends the server, else the datagram
    /// takes the message when it has room, after `NUM_FOR_EDICT`.
    fn h2_sound_channel(
        &mut self,
        context: &mut Context<'_, '_>,
        update: SoundUpdate,
    ) -> Result<(), BuiltinError> {
        let entity = read_parm_edict(context, PARM0)?;
        let channel = read_parm_int(context, PARM1)?;
        if !(0..=H2_MAX_CHANNEL).contains(&channel) {
            return Err(BuiltinError::Host(format!(
                "{}: channel = {channel}",
                update.function()
            )));
        }
        self.h2_entity_sound(context, entity, update.bytes())
    }

    /// `SV_StopSound` and `SV_UpdateSoundPos`: `bytes` for `entity`'s channel, dropped when
    /// the datagram holds more than `MAX_DATAGRAM-4`, else after `NUM_FOR_EDICT` (H2-4.12,
    /// H2-4.26).
    fn h2_entity_sound(
        &mut self,
        context: &mut Context<'_, '_>,
        entity: EdictNumber,
        bytes: usize,
    ) -> Result<(), BuiltinError> {
        if self.engine.buffers.unreliable > LIMIT_MAX_DATAGRAM.saturating_sub(H2_ENTITY_SOUND_SLACK)
        {
            return Ok(());
        }
        num_for_edict(context, entity)?;
        self.write_bytes(context, MessageDest::Broadcast, bytes)
    }

    /// `setpuzzlemodel(e, name)`, `PF_setpuzzlemodel` (H2-4.27): `models/puzzle/name.mdl` as
    /// `setmodel` sets a model, added to the precache list when it is not there.
    fn h2_setpuzzlemodel(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let number = read_parm_edict(context, PARM0)?;
        let name = self.engine.read_parm_string(context, PARM1)?;
        let path = puzzle_path(&name);
        if self.engine.precache_index(Precache::Model, &path).is_none() {
            self.engine
                .precache_hexen2(Precache::Model, &path)
                .map_err(|Overflow| {
                    BuiltinError::from(RuntimeError::Hexen2PuzzleOverflow(Puzzle::Set))
                })?;
        }
        let index = self
            .engine
            .precache_index(Precache::Model, &path)
            .and_then(|i| i32::try_from(i).ok())
            .unwrap_or(0);
        let model = self.engine.strings.make(path.clone().into_bytes());
        write_field_int(context, number, SysField::Model, model)?;
        write_field_float(context, number, SysField::Modelindex, int_to_float(index))?;
        let bounds = self.engine.model_bounds_for(&path);
        super::set_size(
            context,
            number,
            Bounds::new(Vec3::from(bounds.mins), Vec3::from(bounds.maxs)),
        )?;
        self.link_edict(context, number)
    }

    /// The model a call of `setpuzzlemodel(e, name)` (87) names, `models/puzzle/name.mdl`
    /// (H2-4.27): a host that loads models reads its bounds before the call sizes the entity
    /// (H2-10.5).
    ///
    /// # Errors
    ///
    /// Parameter 1 is not a valid string (BUILTIN-2.5).
    pub fn hexen2_puzzle_model(
        &self,
        context: &mut Context<'_, '_>,
    ) -> Result<String, BuiltinError> {
        let name = self.engine.read_parm_string(context, PARM1)?;
        Ok(puzzle_path(&name))
    }

    /// `precache_puzzle_model(name)`, `PF_precache_puzzle_model` (H2-4.27): loading only,
    /// returns `name`, and adds `models/puzzle/name.mdl` to the model list.
    fn h2_precache_puzzle_model(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        if !matches!(context.server(), qc_vm::ServerState::Loading) {
            return Err(BuiltinError::from(RuntimeError::Hexen2PuzzleOutsideSpawn));
        }
        let value = read_parm_raw(context, PARM0)?;
        let text = self.engine.resolve_string(context, value)?;
        write_return_string(context, value)?;
        if Self::bad_precache_string(&text) {
            return Err(BuiltinError::from(RuntimeError::BadString));
        }
        let path = puzzle_path(&text);
        self.engine
            .precache_hexen2(Precache::Model, &path)
            .map_err(|Overflow| {
                BuiltinError::from(RuntimeError::Hexen2PuzzleOverflow(Puzzle::Precache))
            })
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
        if number == EdictNumber::WORLD || number.index() <= context.machine().edicts().maxclients()
        {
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
        let value = number.to_i32().ok_or_else(super::invalid_entity)?;
        super::write_return_edict(context, value)
    }

    /// `precache_sound(s)`, `precache_model(s)` and their numbered sets (H2-4.8): nothing for
    /// a set the copy does not have, else id's checks with Hexen II's messages and lists.
    fn h2_precache(
        &mut self,
        context: &mut Context<'_, '_>,
        kind: Precache,
        edition: Edition,
    ) -> Result<(), BuiltinError> {
        let set = |name: &str| self.engine.cvars.value(name).is_some_and(|v| v != 0.0);
        let runs = match edition {
            Edition::Any => true,
            Edition::Registered => set("registered"),
            Edition::RegisteredOrOem => set("registered") || set("oem"),
        };
        if !runs {
            return Ok(());
        }
        if !matches!(context.server(), qc_vm::ServerState::Loading) {
            return Err(BuiltinError::from(
                RuntimeError::Hexen2PrecacheOutsideSpawn(kind),
            ));
        }
        let value = read_parm_raw(context, PARM0)?;
        let text = self.engine.resolve_string(context, value)?;
        write_return_string(context, value)?;
        if Self::bad_precache_string(&text) {
            return Err(BuiltinError::from(RuntimeError::BadString));
        }
        let name = String::from_utf8_lossy(&text).into_owned();
        self.engine
            .precache_hexen2(kind, &name)
            .map_err(|Overflow| {
                BuiltinError::from(match kind {
                    Precache::Sound => RuntimeError::SoundPrecacheOverflow,
                    Precache::Model => RuntimeError::ModelPrecacheOverflow,
                })
            })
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
            let this = number.to_i32().ok_or_else(super::invalid_entity)?;
            let value = context
                .machine()
                .edicts()
                .edict_num(this)
                .map_err(|_| super::invalid_entity())?;
            write_field_int(context, number, SysField::Chain, chain)?;
            chain = value.bits();
        }
        super::write_return_int(context, chain)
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
        if number == EdictNumber::WORLD || number.index() > context.machine().edicts().maxclients()
        {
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
            .map_err(|_| super::invalid_entity())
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
        let now = self.engine.clock;
        context.machine().edicts_mut().free(number, now);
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
        command.extend_from_slice(super::cstr(&level));
        command.push(b' ');
        command.extend_from_slice(super::cstr(&start));
        command.push(b'\n');
        self.engine.append_command(&command).or(Ok(()))
    }

    /// `ambientsound(pos, samp, vol, atten)`, `PF_ambientsound` (H2-4.11): id's, the sound
    /// number a short.
    fn h2_ambientsound(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let _pos = read_parm_vector(context, PARM0)?;
        let samp = self.engine.read_parm_string(context, PARM1)?;
        let _vol = read_parm_float(context, PARM2)?;
        let _atten = read_parm_float(context, PARM3)?;
        let name = String::from_utf8_lossy(&samp).into_owned();
        if self.engine.precache_index(Precache::Sound, &name).is_none() {
            return Ok(());
        }
        self.write_bytes(context, MessageDest::Init, H2_AMBIENTSOUND_BYTES)
    }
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
    super::write_empty_trace(context, v2)
}

/// `movestep(x, y, z, set_trace)`, `PF_movestep` (H2-4.29): as the mock's `walkmove` judges
/// (DIFF-7.7), `self` moved by the whole vector and not linked; the int 1 or 0.
fn h2_movestep(context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
    let self_num = checked_self(context)?;
    let step = [PARM0, PARM1, PARM2].map(|n| read_parm_float(context, n));
    let [x, y, z] = step;
    let step = [x?, y?, z?];
    let _set_trace = read_parm_float(context, PARM3)?;
    if !super::can_move(context, self_num)? {
        return super::write_return_int(context, 0);
    }
    let origin = read_field_vector(context, self_num, SysField::Origin)?;
    let moved = [0, 1, 2].map(|i| {
        let pick = |v: [f32; 3]| v.get(i).copied().unwrap_or(0.0);
        pick(origin) + pick(step)
    });
    write_field_vector(context, self_num, SysField::Origin, moved)?;
    super::write_return_int(context, 1)
}

/// `models/puzzle/<name>.mdl`, the path a puzzle piece's name stands for (H2-4.27).
fn puzzle_path(name: &[u8]) -> String {
    format!(
        "models/puzzle/{}.mdl",
        String::from_utf8_lossy(super::cstr(name))
    )
}

/// The two sound builtins that name an entity's channel (H2-4.26).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SoundUpdate {
    /// `UpdateSoundPos`, 105.
    Position,
    /// `StopSound`, 106.
    Stop,
}

impl SoundUpdate {
    /// The function its host error names.
    const fn function(self) -> &'static str {
        match self {
            Self::Position => "PF_UpdateSoundPos",
            Self::Stop => "PF_StopSound",
        }
    }

    /// The bytes its message takes.
    const fn bytes(self) -> usize {
        match self {
            Self::Position => H2_SOUND_POS_BYTES,
            Self::Stop => H2_STOPSOUND_BYTES,
        }
    }
}

/// `NUM_FOR_EDICT` of an entity `G_EDICT` already read: the fatal error for a number at or
/// above `num_edicts` (BUILTIN-2.4).
fn num_for_edict(context: &mut Context<'_, '_>, number: EdictNumber) -> Result<(), BuiltinError> {
    if number.index() >= context.machine().edicts().num_edicts() {
        return Err(super::num_for_edict_bad());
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

/// `v_forward`, `v_right` and `v_up`, which `makevectors` leaves (H2-4.2).
fn read_axes(context: &mut Context<'_, '_>) -> Result<hexen2_math::Axes, BuiltinError> {
    Ok(hexen2_math::Axes {
        forward: read_system_vector(context, SysGlobal::VForward)?,
        right: read_system_vector(context, SysGlobal::VRight)?,
        up: read_system_vector(context, SysGlobal::VUp)?,
    })
}

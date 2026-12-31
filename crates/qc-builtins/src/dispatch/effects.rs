// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_cmds.c, PF_sound, PF_ambientsound, PF_particle, PF_lightstyle, PF_makestatic
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/sv_main.c, SV_StartSound, SV_StartParticle

//! Sounds, particles, light styles, and entities that never change.

use qc_edict::system::SysField;
use qc_vm::Context;
use qc_vm::convert::float_to_int;

use super::BaseBuiltins;
use super::engine_vars::read_field;
use super::parms::{
    PARM0, PARM1, PARM2, PARM3, PARM4, read_parm_edictnum, read_parm_float, read_parm_int,
    read_parm_vector,
};
use crate::engine_state::{LIMIT_MAX_DATAGRAM, MessageDest, Precache};
use crate::error::{BuiltinError, FatalError, RuntimeError};

/// `sound`'s volume, `volume * 255`, its attenuation's most and its channels (BUILTIN-12.3).
pub(super) const VOLUME_SCALE: f32 = 255.0;

pub(super) const MAX_ATTENUATION: f32 = 4.0;

pub(super) const MAX_CHANNEL: i32 = 255;

/// `SV_StartSound`'s `if (volume < 0 || volume > 255)` (BUILTIN-12.1, QW-3.8).
pub(super) const SOUND_MAX_VOLUME: i32 = 255;

/// `MAX_DATAGRAM - 16`, the slack a sound or particle needs free (BUILTIN-12.2, BUILTIN-12.5).
pub(super) const BUILTIN_DATAGRAM_SLACK: usize = 16;

/// Bytes a `sound` message occupies with both flags set (BUILTIN-12.3): svc, flags, volume,
/// attenuation, a short channel, the sound byte and three coordinates.
pub(super) const BUILTIN_SOUND_MAX_BYTES: usize = 1 + 1 + 1 + 1 + 2 + 1 + 6;

/// Bytes a `particle` message occupies (BUILTIN-12.5): svc, three coords, three direction
/// chars, count and color.
const BUILTIN_PARTICLE_BYTES: usize = 1 + 6 + 3 + 1 + 1;

/// Bytes an `ambientsound` message occupies (BUILTIN-12.4): svc, three coords, index, volume,
/// attenuation.
const BUILTIN_AMBIENTSOUND_BYTES: usize = 1 + 6 + 1 + 1 + 1;

/// Bytes a `makestatic` message occupies (BUILTIN-12.8): svc, modelindex, frame, colormap,
/// skin and three (coord, angle) pairs.
const BUILTIN_MAKESTATIC_BYTES: usize = 1 + 1 + 1 + 1 + 1 + 3 * (2 + 1);

/// `DEFAULT_SOUND_PACKET_VOLUME` (BUILTIN-12.3).
const BUILTIN_DEFAULT_SOUND_VOLUME: i32 = 255;

impl BaseBuiltins {
    /// `sound(e, chan, samp, vol, atten)` (BUILTIN-12.1 to BUILTIN-12.3).
    pub(super) fn b_sound(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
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
        if self
            .engine
            .precache_index(Precache::Sound, &name)
            .filter(|&i| i >= 1)
            .is_none()
        {
            self.engine
                .print(format!("SV_StartSound: {name} not precacheed\n"));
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
    pub(super) fn b_ambientsound(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        let _pos = read_parm_vector(context, PARM0)?;
        let samp = self.engine.read_parm_string(context, PARM1)?;
        let _vol = read_parm_float(context, PARM2)?;
        let _atten = read_parm_float(context, PARM3)?;
        let name = String::from_utf8_lossy(&samp).into_owned();
        if self.engine.precache_index(Precache::Sound, &name).is_none() {
            self.engine.print(format!("no precache: {name}\n"));
            return Ok(());
        }
        self.write_bytes(context, MessageDest::Init, BUILTIN_AMBIENTSOUND_BYTES)
    }

    /// `particle(o, d, color, count)` (BUILTIN-12.5): to the unreliable datagram; dropped when
    /// nearly full.
    pub(super) fn b_particle(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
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
    /// outside 0 to 63, or outside the room given for styles (LIMIT-6.4), is `invalid
    /// lightstyle`.
    pub(super) fn b_lightstyle(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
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
    pub(super) fn b_makestatic(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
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
}

/// Bytes saved from a `sound` message by the flags id omits (BUILTIN-12.3): the volume byte
/// when the volume is the default, and the attenuation byte when `atten` is 1.0.
pub(super) fn sound_flag_savings(volume: i32, atten: f32) -> usize {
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

// SPDX-License-Identifier: GPL-3.0-or-later

//! Hexen II's sounds: starting one, stopping it, and moving it with its entity.

use qc_edict::EdictNumber;
use qc_vm::Context;
use qc_vm::convert::float_to_int;

use super::num_for_edict;
use crate::dispatch::BaseBuiltins;
use crate::dispatch::effects::{
    BUILTIN_DATAGRAM_SLACK, BUILTIN_SOUND_MAX_BYTES, MAX_ATTENUATION, SOUND_MAX_VOLUME,
    VOLUME_SCALE, sound_flag_savings,
};
use crate::dispatch::parms::{
    PARM0, PARM1, PARM2, PARM3, PARM4, cstr, read_parm_edict, read_parm_float, read_parm_int,
    read_parm_vector,
};
use crate::engine_state::{LIMIT_MAX_DATAGRAM, MessageDest, Precache};
use crate::error::{BuiltinError, FatalError};

/// Bytes `SV_StopSound` writes, `svc_stopsound` and the channel short (H2-4.12).
const H2_STOPSOUND_BYTES: usize = 1 + 2;

/// The room `SV_StopSound` and `SV_UpdateSoundPos` need, `sv.datagram.cursize >
/// MAX_DATAGRAM-4` (H2-4.12, H2-4.26).
const H2_ENTITY_SOUND_SLACK: usize = 4;

/// Bytes `SV_UpdateSoundPos` writes: `svc_sound_update_pos`, the channel short and three
/// coordinates (H2-4.26).
const H2_SOUND_POS_BYTES: usize = 1 + 2 + 3 * 2;

/// The highest sound channel, `channel > 7` failing (H2-4.12).
const H2_MAX_CHANNEL: i32 = 7;

/// The sample whose `sound` stops the channel, compared without case (H2-4.12).
const H2_NULL_SOUND: &[u8] = b"misc/null.wav";

/// Bytes Hexen II's `ambientsound` writes under protocol 19: `svc_spawnstaticsound`, three
/// coordinates, the sound number as a short, volume and attenuation (H2-4.11).
const H2_AMBIENTSOUND_BYTES: usize = 1 + 3 * 2 + 2 + 1 + 1;

/// The two sound builtins that name an entity's channel (H2-4.26).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SoundUpdate {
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

impl BaseBuiltins {
    /// `sound(e, chan, samp, vol, atten)`, `PF_sound` and `SV_StartSound` (H2-4.12): every
    /// argument read first, `misc/null.wav` stopping the channel, the range checks host errors.
    pub(super) fn h2_sound(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let entity = read_parm_edict(context, PARM0)?;
        let channel = read_parm_int(context, PARM1)?;
        let sample = self.engine.read_parm_string(context, PARM2)?;
        let volume = float_to_int(read_parm_float(context, PARM3)? * VOLUME_SCALE);
        let atten = read_parm_float(context, PARM4)?;
        if cstr(&sample).eq_ignore_ascii_case(H2_NULL_SOUND) {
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
        let name = String::from_utf8_lossy(cstr(&sample)).into_owned();
        // From entry 1 to MAX_SOUNDS; a sound past 255 is sent as its overflow flag and the
        // number less 256, in the same bytes.
        if self
            .engine
            .precache_index(Precache::Sound, &name)
            .filter(|&i| i >= 1)
            .is_none()
        {
            self.engine
                .print(format!("SV_StartSound: {name} not precached\n"));
            return Ok(());
        }
        num_for_edict(context, entity)?;
        let bytes = BUILTIN_SOUND_MAX_BYTES.saturating_sub(sound_flag_savings(volume, atten));
        self.write_bytes(context, MessageDest::Broadcast, bytes)
    }

    /// `UpdateSoundPos(e, chan)` and `StopSound(e, chan)`, `PF_UpdateSoundPos` and
    /// `PF_StopSound` (H2-4.26): a channel outside 0 to 7 ends the server, else the datagram
    /// takes the message when it has room, after `NUM_FOR_EDICT`.
    pub(super) fn h2_sound_channel(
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

    /// `ambientsound(pos, samp, vol, atten)`, `PF_ambientsound` (H2-4.11): id's, the sound
    /// number a short.
    pub(super) fn h2_ambientsound(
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
        self.write_bytes(context, MessageDest::Init, H2_AMBIENTSOUND_BYTES)
    }
}

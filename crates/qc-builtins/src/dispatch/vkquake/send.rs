// SPDX-License-Identifier: GPL-3.0-or-later

//! vkQuake's builtins that send something to the players.

use qc_edict::system::SysGlobal;
use qc_vm::Context;
use qc_vm::convert::float_to_int;

use super::BaseBuiltins;
use crate::dispatch::effects::{MAX_ATTENUATION, MAX_CHANNEL, VOLUME_SCALE};
use crate::dispatch::engine_vars::read_system_global_entity;
use crate::dispatch::parms::{
    PARM0, PARM1, PARM2, PARM3, PARM4, cstr, entity_num_for, num_for_edict_bad, read_parm_edict,
    read_parm_float, read_parm_int, read_parm_vector,
};
use crate::engine_state::{MessageDest, Overflow, Precache, VKQUAKE_MAX_DATAGRAM};
use crate::error::{BuiltinError, FatalError};

/// The bytes of vkQuake's `particle` message, and the room `SV_StartParticle` needs
/// (BUILTIN-18.41): svc, three four-byte coordinates, three direction chars, count and color.
const VKQUAKE_PARTICLE_BYTES: usize = 1 + 3 * 4 + 3 + 1 + 1;

/// vkQuake's `MULTICAST_INIT`, the multicast kind that writes the signon buffers (BUILTIN-18.40).
const MULTICAST_INIT: i32 = 8;

impl BaseBuiltins {
    /// `sound(e, chan, samp, vol, atten)`, vkQuake's `PF_sound` and `SV_StartSound`
    /// (BUILTIN-18.41): `e` through `G_EDICT` and the sample read first; an empty sample does
    /// nothing; a volume below 0, an attenuation outside 0 to 4 or a channel outside 0 to 255
    /// is the host error; a sample not precached does nothing, then `e` through
    /// `NUM_FOR_EDICT`. The message goes to each client's datagram, which
    /// `EngineState` does not keep.
    pub(super) fn b_vk_sound(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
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
    pub(super) fn b_vk_particle(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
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
    pub(super) fn b_vk_ambientsound(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        let _pos = read_parm_vector(context, PARM0)?;
        let _samp = self.engine.read_parm_string(context, PARM1)?;
        let _vol = read_parm_float(context, PARM2)?;
        let _atten = read_parm_float(context, PARM3)?;
        Ok(())
    }

    /// `makestatic(e)`, vkQuake's `PF_sv_makestatic` (BUILTIN-18.41): `e` through `G_EDICT`,
    /// its state kept from its fields, then freed; no signon buffer is written.
    pub(super) fn b_vk_makestatic(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        let number = read_parm_edict(context, PARM0)?;
        let now = self.engine.clock;
        context.machine().edicts_mut().free(number, now);
        Ok(())
    }

    /// `multicast(org, to)`, vkQuake's `PF_multicast` and `SV_Multicast` (BUILTIN-18.40):
    /// `msg_entity` through `NUM_FOR_EDICT`; `MULTICAST_INIT` (8) puts the multicast buffer in
    /// the signon buffers, a new one when it does not fit; every kind then empties the
    /// multicast buffer.
    pub(super) fn b_multicast(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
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
}

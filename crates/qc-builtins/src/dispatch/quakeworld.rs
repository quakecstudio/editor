// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/pr_cmds.c, pr_builtin, PF_logfrag, PF_setmodel, PF_setsize, PF_sound
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_send.c, SV_StartSound

//! QuakeWorld's table: the builtins that it has in place of Quake's, and the ones that it adds.

use qc_edict::system::{SysField, SysGlobal};
use qc_progs::QW_LIMIT_MAX_CLIENTS;
use qc_vm::Context;
use qc_vm::convert::{float_to_int, int_to_float};
use qs_units::{Bounds, Vec3};

use super::BaseBuiltins;
use super::effects::{MAX_ATTENUATION, SOUND_MAX_VOLUME, VOLUME_SCALE};
use super::engine_vars::{read_system_global_entity, write_field_float, write_field_int};
use super::message::LONG_BYTES;
use super::parms::{
    PARM0, PARM1, PARM2, PARM3, PARM4, cstr, entity_num_for, read_parm_edict, read_parm_edictnum,
    read_parm_float, read_parm_int, read_parm_raw, read_parm_vector, write_return_string,
};
use super::placing::set_size;
use crate::engine_state::{MessageDest, Precache, SetString, StaticBuffer};
use crate::error::{BuiltinError, FatalError, RuntimeError};
use crate::info::{InfoTable, InfoValue};
use crate::userinfo::ClientSlot;

/// QuakeWorld's `MULTICAST_PVS_R`, the last multicast kind (QW-3.10).
const QW_MULTICAST_PVS_R: i32 = 5;

/// QuakeWorld's `SV_StartSound`'s `if (channel < 0 || channel > 15)` (QW-3.8).
const QW_MAX_CHANNEL: i32 = 15;

/// QuakeWorld's `PF_setmodel`'s `if (m[0] == '*')`: an inline model's name (QW-3.6).
pub const INLINE_MODEL_PREFIX: u8 = b'*';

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

impl BaseBuiltins {
    /// The builtin `number` of QuakeWorld's table where it is not Quake's (QW-3.2), under any
    /// profile; `None` sends the number on to the table both games share. #48 is `PF_Fixme` in
    /// QuakeWorld's table, so `particle` is not there; `logfrag` (79) and `stof` (81) are
    /// QuakeWorld's own, and `infokey` (80) and `multicast` (82) the server's (QW-3.3).
    pub(super) fn quake_world_builtin(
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
        set_size(
            context,
            number,
            Bounds::new(Vec3::from(bounds.mins), Vec3::from(bounds.maxs)),
        )?;
        self.link_edict(context, number)
    }

    /// `setsize(e, min, max)`, QuakeWorld's `PF_setsize` (QW-3.7): `mins`, `maxs` and `size`
    /// set and the edict linked, with no test of backwards bounds.
    fn b_qw_setsize(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let number = read_parm_edict(context, PARM0)?;
        let min = read_parm_vector(context, PARM1)?;
        let max = read_parm_vector(context, PARM2)?;
        set_size(
            context,
            number,
            Bounds::new(Vec3::from(min), Vec3::from(max)),
        )?;
        self.link_edict(context, number)
    }

    /// `sound(e, chan, samp, vol, atten)`, QuakeWorld's `PF_sound` and `SV_StartSound`
    /// (QW-3.8): the sample read, then the volume, attenuation and channel, up to 15, checked in
    /// that order; a sample
    /// not precached does nothing; then `e` through `NUM_FOR_EDICT`. The message goes to the
    /// multicast buffer, which `EngineState` does not keep.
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
        let value = self.engine.strings.set_returned(buffer, text);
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
        self.engine.append_command(&command);
        Ok(())
    }

    /// `logfrag(killer, killed)`, QuakeWorld's `PF_logfrag` (QW-3.3): both edicts through
    /// `NUM_FOR_EDICT`, then, for two clients, a line in the frag log, which `EngineState`
    /// does not keep.
    fn b_logfrag(context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        read_parm_edictnum(context, PARM0)?;
        read_parm_edictnum(context, PARM1)?;
        Ok(())
    }
}

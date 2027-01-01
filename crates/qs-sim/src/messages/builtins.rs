// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2002-2009 John Fitzgibbons and others
// Copyright (C) 2010-2014 QuakeSpasm developers
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/sv_main.c, SV_StartSound, SV_StartParticle
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/host.c, SV_BroadcastPrintf
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_cmds.c, PF_bprint, PF_sprint, PF_centerprint, PF_dprint, PF_stuffcmd, PF_sound, PF_ambientsound, PF_particle, PF_lightstyle, PF_makestatic, PF_WriteByte, PF_WriteChar, PF_WriteShort, PF_WriteLong, PF_WriteCoord, PF_WriteAngle, PF_WriteString, PF_WriteEntity
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/pr_cmds.c, PF_localsound
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/sv_main.c, SV_LocalSound
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/pr_edict.c, NUM_FOR_EDICT

//! The bytes of the builtins that send something, such as `sound` and `WriteByte` (NET-5).
//! `qc-builtins` checks the call and counts its bytes; a `mirror_` function here then writes them.

use qc_builtins::engine_state::Precache;
use qc_edict::EdictNumber;
use qc_progs::Game;
use qc_vm::RunError;
use qc_vm::convert::float_to_int;

use super::{
    ATTENUATION_SCALE, Message, Overflow, SOUND_CHANNEL_SHIFT, VOLUME_SCALE, WRITE_ANGLE,
    WRITE_BYTE, WRITE_CHAR, WRITE_COORD, WRITE_ENTITY, WRITE_LONG, WRITE_SHORT, WRITE_STRING,
};
use crate::builtins::{PARM0, PARM1, PARM2, PARM3, PARM4};
use crate::protocol::{
    B_ALPHA, B_LARGEFRAME, B_LARGEMODEL, B_SCALE, DEFAULT_SOUND_PACKET_VOLUME, EntAlpha, EntScale,
    HIGH_BYTE, ProtocolVersion, SND_ATTENUATION, SND_LARGEENTITY, SND_LARGESOUND, SND_VOLUME,
    SVC_CENTERPRINT, SVC_LIGHTSTYLE, SVC_LOCALSOUND, SVC_PARTICLE, SVC_PRINT, SVC_SOUND,
    SVC_SPAWNSTATIC, SVC_SPAWNSTATIC2, SVC_SPAWNSTATICSOUND, SVC_SPAWNSTATICSOUND2, SVC_STUFFTEXT,
};
use crate::server::ServerCall;

/// The bytes `SV_LocalSound` writes, which must fit (RRE-2.4).
const LOCALSOUND_BYTES: usize = 4;
/// `particle`'s direction, `dir * 16` as a signed byte (BUILTIN-12.5).
const PARTICLE_DIR_SCALE: f32 = 16.0;
/// The first entity a sound's short cannot carry beside its channel, `ent >= 8192` (NET-6.7).
const LARGE_SOUND_ENTITY: i32 = 8192;
/// The channels a sound's short carries, `channel >= 8` (BUILTIN-18.47).
const SOUND_CHANNELS: i32 = 8;

/// `MAX_DATAGRAM-16`: how full the datagram may be for a sound.
const SOUND_SLACK: usize = 16;

/// What `SV_StartSound` is given.
#[derive(Clone, Debug)]
pub(crate) struct SoundStart {
    pub(crate) entity: EdictNumber,
    pub(crate) channel: i32,
    pub(crate) sample: Vec<u8>,
    /// 0 to 255.
    pub(crate) volume: i32,
    pub(crate) attenuation: f32,
}

impl ServerCall<'_, '_, '_> {
    /// The joined text of the string parameters from `first` (BUILTIN-7.3); with a
    /// localization loaded, `PF_VarString`'s localized text (RRE-1.9, RRE-1.6).
    pub(crate) fn joined_text(&self, first: u16) -> Vec<u8> {
        let argc = u16::try_from(self.vm.machine_view().argc()).unwrap_or(u16::MAX);
        let parms: Vec<Vec<u8>> = (first..argc)
            .map(|n| self.string_text(self.vm.parm_raw(n)))
            .collect();
        let localization = &self.server.builtins.engine().localization;
        if localization.is_empty() {
            return parms.concat();
        }
        localization.pf_var_string(&parms)
    }

    /// `WriteString`'s string: localized when a localization is loaded (RRE-1.9, RRE-1.6).
    fn written_text(&self, value: i32) -> Vec<u8> {
        let text = self.string_text(value);
        let localization = &self.server.builtins.engine().localization;
        if localization.is_empty() {
            return text;
        }
        localization.loc_get_string(&text).to_vec()
    }

    /// `bprint`: `svc_print` and the joined text to every active, spawned client
    /// (BUILTIN-11.1).
    pub(crate) fn mirror_bprint(&mut self) {
        let text = self.joined_text(0);
        self.broadcast_print(&text);
    }

    /// `SV_BroadcastPrintf`: `svc_print` and `text` to every active, spawned client
    /// (BUILTIN-11.1, NET-7.6).
    pub(crate) fn broadcast_print(&mut self, text: &[u8]) {
        for client in self.server.clients.iter_mut() {
            if client.is_active() && client.is_spawned() {
                client.message.write_byte(SVC_PRINT);
                client.message.write_string(text);
            }
        }
    }

    /// `sprint` and `centerprint`: `svc` and the joined text from PARM1 to the client slot
    /// PARM0 names, when it is one (BUILTIN-11.2).
    pub(crate) fn mirror_client_print(&mut self, svc: i32) {
        let value = self.vm.parm_raw(PARM0);
        let n = self.edict_of(value);
        if !self.is_client_slot(n) {
            return;
        }
        let text = self.joined_text(1);
        if let Some(client) = self.server.clients.of_edict_mut(n) {
            client.message.write_byte(svc);
            client.message.write_string(&text);
            if svc == SVC_CENTERPRINT {
                client.show_bot(&text);
            }
        }
    }

    /// `localsound (client, sample)`, `PF_localsound` and `SV_LocalSound` (RRE-2.1): to a
    /// client, `svc_localsound`, a field byte and the sample's precache index as a byte; an
    /// edict that is no client, a sample not precached, an index of 256 or more under
    /// protocol 15, or a message with fewer than 4 bytes free sends nothing.
    ///
    /// # Errors
    ///
    /// The host error `NUM_FOR_EDICT: bad pointer` for an entity outside the edicts in use
    /// (RRE-2.4).
    pub(crate) fn local_sound(&mut self) -> Result<(), RunError> {
        let n = self.num_for_edict(self.vm.parm_raw(PARM0))?;
        let sample = self.string_text(self.vm.parm_raw(PARM1));
        if !self.is_client_slot(n) {
            // "tried to localsound to a non-client"
            return Ok(());
        }
        let name = String::from_utf8_lossy(&sample).into_owned();
        let Some(index) = self
            .server
            .builtins
            .engine()
            .precache_index(Precache::Sound, &name)
            .filter(|&i| i >= 1)
        else {
            // "SV_LocalSound: <sample> not precached"
            return Ok(());
        };
        // PROTOCOL_NETQUAKE has no SND_LARGESOUND (NET-6.7).
        let large = index > usize::from(u8::MAX);
        if large && self.server.messages.protocol.is_netquake() {
            return Ok(());
        }
        let index = i32::try_from(index).unwrap_or(0);
        let Some(client) = self.server.clients.of_edict_mut(n) else {
            return Ok(());
        };
        let message = &mut client.message;
        if message.len() > message.max().saturating_sub(LOCALSOUND_BYTES) {
            return Ok(());
        }
        message.write_byte(SVC_LOCALSOUND);
        if large {
            message.write_byte(SND_LARGESOUND);
            message.write_short(index);
        } else {
            message.write_byte(0);
            message.write_byte(index);
        }
        Ok(())
    }

    /// QuakeSpasm's `G_EDICTNUM` (RRE-2.4): the entity's byte offset divided by the edict size,
    /// truncated as C's `/` is, with no check that it falls on an edict, or its number with FTE's
    /// opcodes (FTEVM-2.7); a number below 0 or at
    /// or past `num_edicts` is the host error `NUM_FOR_EDICT: bad pointer`.
    fn num_for_edict(&self, value: i32) -> Result<usize, RunError> {
        let edicts = self.vm.machine_view().edicts();
        let layout = edicts.layout();
        let step = if layout.profile().runs_fte_vm() {
            1
        } else {
            layout.edict_size()
        };
        value
            .checked_div(step)
            .and_then(|n| usize::try_from(n).ok())
            .filter(|&n| n < edicts.num_edicts())
            .ok_or_else(|| {
                self.vm.run_error(qc_vm::ErrorKind::Host {
                    message: "NUM_FOR_EDICT: bad pointer".to_owned(),
                })
            })
    }

    /// `stuffcmd`: `svc_stufftext` and PARM1 to the client (BUILTIN-11.4).
    pub(crate) fn mirror_stuffcmd(&mut self) {
        let value = self.vm.parm_raw(PARM0);
        let n = self.edict_of(value);
        let text = self.string_text(self.vm.parm_raw(PARM1));
        if let Some(client) = self.server.clients.of_edict_mut(n) {
            client.message.write_byte(SVC_STUFFTEXT);
            client.message.write_string(&text);
            client.stuff_bot(&text);
        }
    }

    /// The sound that the program's call of `sound` asks for.
    pub(crate) fn called_sound(&self) -> SoundStart {
        SoundStart {
            entity: EdictNumber::new(self.edict_of(self.vm.parm_raw(PARM0))),
            channel: float_to_int(self.vm.parm_float(PARM1)),
            sample: self.string_text(self.vm.parm_raw(PARM2)),
            // BUILTIN-18.41: vkQuake plays a louder sound at 255; the others refuse it.
            volume: float_to_int(self.vm.parm_float(PARM3) * VOLUME_SCALE)
                .min(DEFAULT_SOUND_PACKET_VOLUME),
            attenuation: self.vm.parm_float(PARM4),
        }
    }

    /// `SV_StartSound` for a sound that the server itself starts (NET-5.2).
    pub(crate) fn start_sound(&mut self, sound: &SoundStart) -> Result<(), RunError> {
        if self.server.builtins.engine().profile.starts_as_fte() {
            return self.start_sound_fte(sound);
        }
        let game = self.game();
        let precached = match game {
            Game::QuakeWorld => return self.start_sound_quakeworld(sound),
            Game::Quake => "precacheed",
            Game::Hexen2 => "precached",
        };
        let datagram = &self.server.messages.datagram;
        let before = datagram.len();
        if before > datagram.max().saturating_sub(SOUND_SLACK) {
            return Ok(());
        }
        let name = String::from_utf8_lossy(&sound.sample).into_owned();
        let engine = self.server.builtins.engine();
        let number = engine.precache_index(Precache::Sound, &name);
        if number.is_none_or(|number| number == 0) {
            let told = format!("SV_StartSound: {name} not {precached}\n");
            return self.con_printf(told.as_bytes());
        }
        match game {
            Game::Hexen2 => self.hexen2_sound(sound),
            Game::Quake | Game::QuakeWorld => self.start_sound_quake(sound),
        }
        let written = self.server.messages.datagram.len().saturating_sub(before);
        let count = &mut self.server.builtins.engine_mut().buffers.unreliable;
        *count = count.saturating_add(written);
        Ok(())
    }

    /// `sound`'s bytes to the unreliable datagram (BUILTIN-12.3), once `qc-builtins` has
    /// accepted the call.
    pub(crate) fn mirror_sound(&mut self) {
        self.start_sound_quake(&self.called_sound());
    }

    /// The bytes of `SV_StartSound` to the unreliable datagram (BUILTIN-12.3).
    fn start_sound_quake(&mut self, sound: &SoundStart) {
        let SoundStart {
            entity: ent,
            channel,
            ref sample,
            volume,
            attenuation,
        } = *sound;
        let ent = ent.index();
        let name = String::from_utf8_lossy(sample).into_owned();
        let Some(sound_num) = self
            .server
            .builtins
            .engine()
            .precache_index(Precache::Sound, &name)
            .filter(|&i| i >= 1)
            .and_then(|i| i32::try_from(i).ok())
        else {
            return;
        };
        let centre = self.centre(ent);
        let mut field_mask = 0;
        if volume != DEFAULT_SOUND_PACKET_VOLUME {
            field_mask |= SND_VOLUME;
        }
        #[expect(
            clippy::float_cmp,
            reason = "spec BUILTIN-12.3: the attenuation flag is set when atten is not 1.0 exactly"
        )]
        if attenuation != 1.0 {
            field_mask |= SND_ATTENUATION;
        }
        let number = i32::try_from(ent).unwrap_or(0);
        // NET-6.7: FitzQuake's large entity and sound, which 15 does not send at all. Only
        // vkQuake accepts a channel past 7, whose byte `SND_LARGEENTITY` adds (BUILTIN-18.47).
        let netquake = self.server.messages.protocol.is_netquake();
        if number >= LARGE_SOUND_ENTITY || channel >= SOUND_CHANNELS {
            if netquake {
                return;
            }
            field_mask |= SND_LARGEENTITY;
        }
        if sound_num > i32::from(u8::MAX) {
            if netquake {
                return;
            }
            field_mask |= SND_LARGESOUND;
        }
        let datagram = &mut self.server.messages.datagram;
        datagram.write_byte(SVC_SOUND);
        datagram.write_byte(field_mask);
        if field_mask & SND_VOLUME != 0 {
            datagram.write_byte(volume);
        }
        if field_mask & SND_ATTENUATION != 0 {
            datagram.write_byte(float_to_int(attenuation * ATTENUATION_SCALE));
        }
        if field_mask & SND_LARGEENTITY != 0 {
            datagram.write_short(number);
            datagram.write_byte(channel);
        } else {
            datagram.write_short((number << SOUND_CHANNEL_SHIFT) | channel);
        }
        if field_mask & SND_LARGESOUND != 0 {
            datagram.write_short(sound_num);
        } else {
            datagram.write_byte(sound_num);
        }
        for c in centre.get() {
            datagram.write_coord(c);
        }
    }

    /// `ambientsound`'s bytes to the signon buffer (BUILTIN-12.4).
    pub(crate) fn mirror_ambientsound(&mut self) {
        let pos = self.vm.parm_vector(PARM0);
        let sample = self.string_text(self.vm.parm_raw(PARM1));
        let vol = self.vm.parm_float(PARM2);
        let atten = self.vm.parm_float(PARM3);
        let name = String::from_utf8_lossy(&sample).into_owned();
        let Some(sound_num) = self
            .server
            .builtins
            .engine()
            .precache_index(Precache::Sound, &name)
            .and_then(|i| i32::try_from(i).ok())
        else {
            return;
        };
        // NET-6.5: a sound past 255 is `svc_spawnstaticsound2`'s, which 15 does not send.
        let large = sound_num > i32::from(u8::MAX);
        if large && self.server.messages.protocol.is_netquake() {
            return;
        }
        let signon = &mut self.server.messages.signon;
        signon.write_byte(if large {
            SVC_SPAWNSTATICSOUND2
        } else {
            SVC_SPAWNSTATICSOUND
        });
        for c in pos {
            signon.write_coord(c);
        }
        if large {
            signon.write_short(sound_num);
        } else {
            signon.write_byte(sound_num);
        }
        signon.write_byte(float_to_int(vol * VOLUME_SCALE));
        signon.write_byte(float_to_int(atten * ATTENUATION_SCALE));
    }

    /// `particle`'s bytes to the unreliable datagram (BUILTIN-12.5).
    pub(crate) fn mirror_particle(&mut self) {
        let org = self.vm.parm_vector(PARM0);
        let dir = self.vm.parm_vector(PARM1);
        let color = float_to_int(self.vm.parm_float(PARM2));
        let count = float_to_int(self.vm.parm_float(PARM3));
        let datagram = &mut self.server.messages.datagram;
        datagram.write_byte(SVC_PARTICLE);
        for c in org {
            datagram.write_coord(c);
        }
        for d in dir {
            datagram.write_byte(
                float_to_int(d * PARTICLE_DIR_SCALE).clamp(i32::from(i8::MIN), i32::from(i8::MAX)),
            );
        }
        datagram.write_byte(count);
        datagram.write_byte(color);
    }

    /// `lightstyle`'s bytes to every active or spawned client while the server is active
    /// (BUILTIN-12.7).
    pub(crate) fn mirror_lightstyle(&mut self) {
        if !self.server.builtins.engine().server_active {
            return;
        }
        let style = float_to_int(self.vm.parm_float(PARM0));
        let value = self.string_text(self.vm.parm_raw(PARM1));
        for client in self.server.clients.iter_mut() {
            if client.is_active() || client.is_spawned() {
                client.message.write_byte(SVC_LIGHTSTYLE);
                client.message.write_byte(style);
                client.message.write_string(&value);
            }
        }
    }

    /// `makestatic`'s bytes to the signon buffer (BUILTIN-12.8), read from the edict before
    /// `qc-builtins` frees it; none for a static QuakeSpasm does not send (NET-6.5).
    pub(crate) fn static_bytes(&mut self) -> Result<Vec<u8>, RunError> {
        let ent = self.edict_of(self.vm.parm_raw(PARM0));
        let model = self.string_text(self.entity_raw(ent, "model"));
        let modelindex = self.model_index(&model)?;
        let frame = float_to_int(self.float(ent, "frame"));
        let alpha = self.kept_alpha(ent);
        let messages = &self.server.messages;
        let protocol = messages.protocol;
        let mut bits = 0;
        // "don't send invisible static entities": id's 15 has no alpha.
        if !protocol.is_netquake() && alpha.is_zero() {
            return Ok(Vec::new());
        }
        let mut scale = EntScale::DEFAULT;
        if protocol.is_netquake() {
            // "can't display the correct model & frame, so don't show it at all"
            if modelindex & HIGH_BYTE != 0 || frame & HIGH_BYTE != 0 {
                return Ok(Vec::new());
            }
        } else {
            if modelindex & HIGH_BYTE != 0 {
                bits |= B_LARGEMODEL;
            }
            if frame & HIGH_BYTE != 0 {
                bits |= B_LARGEFRAME;
            }
            if alpha != EntAlpha::DEFAULT {
                bits |= B_ALPHA;
            }
            match protocol.version() {
                ProtocolVersion::Rmq => {
                    scale = self.scale_of(ent);
                    if scale != EntScale::DEFAULT {
                        bits |= B_SCALE;
                    }
                }
                ProtocolVersion::NetQuake
                | ProtocolVersion::FitzQuake
                | ProtocolVersion::Hexen2 => {}
            }
        }
        let mut out = messages.message(messages.sizes.signon, Overflow::Fatal);
        if bits == 0 {
            out.write_byte(SVC_SPAWNSTATIC);
        } else {
            out.write_byte(SVC_SPAWNSTATIC2);
            out.write_byte(bits);
        }
        out.write_sized((bits, B_LARGEMODEL), modelindex);
        out.write_sized((bits, B_LARGEFRAME), frame);
        out.write_byte(float_to_int(self.float(ent, "colormap")));
        out.write_byte(float_to_int(self.float(ent, "skin")));
        let origin = self.vector(ent, "origin").get();
        let angles = self.angles(ent, "angles");
        for (o, a) in origin.into_iter().zip(angles) {
            out.write_coord(o);
            out.write_angle(a);
        }
        if bits & B_ALPHA != 0 {
            out.write_byte(i32::from(alpha.byte()));
        }
        if bits & B_SCALE != 0 {
            out.write_byte(i32::from(scale.byte()));
        }
        Ok(out.take())
    }

    /// The buffer a `Write*` builtin's PARM0 names (BUILTIN-13.1, BUILTIN-18.40), `None` for an edict that is
    /// no client slot.
    pub(super) fn write_dest(&mut self) -> Option<&mut Message> {
        let to = float_to_int(self.vm.parm_float(PARM0));
        let msg_entity = self.edict_of(self.global("msg_entity").as_i32());
        let messages = &mut self.server.messages;
        match to {
            0 => Some(&mut messages.datagram),
            1 => self
                .server
                .clients
                .of_edict_mut(msg_entity)
                .map(|client| &mut client.message),
            2 => Some(&mut messages.reliable_datagram),
            3 => Some(&mut messages.signon),
            // BUILTIN-18.40: `MSG_EXT_MULTICAST` and `MSG_EXT_ENTITY`, which `qc-builtins`
            // refuses under any other engine.
            4 | 5 => Some(&mut messages.multicast),
            _ => None,
        }
    }

    /// A `Write*` builtin's bytes (BUILTIN-13.2), `number` its builtin number.
    pub(crate) fn mirror_write(&mut self, number: u32) {
        let value = self.vm.parm_float(PARM1);
        let raw = self.vm.parm_raw(PARM1);
        let text = (number == WRITE_STRING).then(|| self.written_text(raw));
        let entity =
            (number == WRITE_ENTITY).then(|| i32::try_from(self.edict_of(raw)).unwrap_or(0));
        let Some(message) = self.write_dest() else {
            return;
        };
        match number {
            WRITE_BYTE | WRITE_CHAR => message.write_byte(float_to_int(value)),
            WRITE_SHORT => message.write_short(float_to_int(value)),
            WRITE_LONG => message.write_long(float_to_int(value)),
            WRITE_COORD => message.write_coord(value),
            WRITE_ANGLE => message.write_angle(value),
            WRITE_STRING => message.write_string(&text.unwrap_or_default()),
            WRITE_ENTITY => message.write_short(entity.unwrap_or(0)),
            _ => {}
        }
    }

    // ---- connecting (NET-2) ----
}

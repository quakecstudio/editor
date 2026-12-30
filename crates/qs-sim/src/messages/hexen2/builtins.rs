// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/sv_main.c, SV_StartSound, SV_StopSound, SV_UpdateSoundPos, SV_StartParticle2, SV_StartParticle3, SV_StartParticle4
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/sv_effect.c, SV_SendEffect, SV_UpdateEffects
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/pr_cmds.c, PF_rain_go, PF_particleexplosion, PF_doWhiteFlash, PF_endeffect, PF_makestatic, PF_ambientsound, PF_plaque_draw, PF_lightstylestatic, PF_setclass

//! The bytes of Hexen II's message builtins where they are not Quake's (H2-13.16), written
//! once `qc-builtins` has accepted the call, as Quake's are (NET-5.1).

use qc_builtins::hexen2_effects::{Effect, EffectParams, EffectSlot};
use qc_vm::convert::{double_to_int, float_to_int, int_to_float};
use qc_vm::{ErrorKind, RunError};

use super::super::builtins::SoundStart;
use super::super::{ATTENUATION_SCALE, Message, Overflow, SOUND_CHANNEL_SHIFT, VOLUME_SCALE};
use super::{ABSLIGHT_STEPS, BYTE, SCALE_STEPS};
use crate::ClientId;
use crate::builtins::{PARM0, PARM1, PARM2, PARM3, PARM4, PARM5};
use crate::clients::Lifecycle;
use crate::protocol::hexen2::{
    SND_OVERFLOW, SVC_END_EFFECT, SVC_PARTICLE_EXPLOSION, SVC_PARTICLE2, SVC_PARTICLE3,
    SVC_PARTICLE4, SVC_PLAQUE, SVC_RAINEFFECT, SVC_SOUND_UPDATE_POS, SVC_START_EFFECT,
    SVC_STOPSOUND,
};
use crate::protocol::{
    DEFAULT_SOUND_PACKET_VOLUME, SND_ATTENUATION, SND_VOLUME, SVC_LIGHTSTYLE, SVC_SOUND,
    SVC_SPAWNSTATIC, SVC_SPAWNSTATICSOUND, SVC_STUFFTEXT,
};
use crate::server::ServerCall;
use qc_builtins::Precache;
use qc_types::{PROGS_OFS_RETURN, Slot};

/// `MAX_SOUNDS_OLD`: a sound number at or past it is sent less it, with `SND_OVERFLOW`.
pub(crate) const H2_MAX_SOUNDS_OLD: i32 = 256;
/// The sample `SV_StartSound` stops the channel for instead of playing (H2-13.16).
const H2_NULL_SOUND: &[u8] = b"misc/null.wav";
/// `"wf\n"`, the white flash `PF_doWhiteFlash` stuffs (H2-13.16).
const WHITE_FLASH: &[u8] = b"wf\n";

/// Which of a channel's sound messages `stopsound` and `updatesoundpos` send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ChannelSound {
    /// `SV_StopSound`.
    Stop,
    /// `SV_UpdateSoundPos`.
    Position,
}

/// Which of `SV_StartParticle2`, `3` and `4` a builtin calls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Particles {
    /// `particle2(org, dmin, dmax, color, effect, count)`, 42.
    Box,
    /// `particle3(org, box, color, effect, count)`, 85.
    Cube,
    /// `particle4(org, radius, color, effect, count)`, 86.
    Ball,
}

impl ServerCall<'_, '_, '_> {
    /// `sound(e, chan, samp, vol, atten)`'s bytes, `SV_StartSound` (H2-13.16): `SND_OVERFLOW`
    /// and the number less 256 for a sound past 255; `misc/null.wav` stops the channel.
    pub(crate) fn hexen2_sound(&mut self) {
        let sound = self.sound_asked_for();
        self.start_sound_hexen2(&sound);
    }

    pub(crate) fn start_sound_hexen2(&mut self, sound: &SoundStart) {
        let SoundStart {
            entity,
            channel,
            ref sample,
            volume,
            attenuation,
        } = *sound;
        let ent = entity.index();
        if sample.eq_ignore_ascii_case(H2_NULL_SOUND) {
            self.hexen2_channel_sound(ent, channel, ChannelSound::Stop);
            return;
        }
        let name = String::from_utf8_lossy(sample).into_owned();
        let Some(mut sound_num) = self
            .server
            .builtins
            .engine()
            .precache_index(Precache::Sound, &name)
            .and_then(|i| i32::try_from(i).ok())
        else {
            return;
        };
        let mut field_mask = 0;
        if volume != DEFAULT_SOUND_PACKET_VOLUME {
            field_mask |= SND_VOLUME;
        }
        #[expect(
            clippy::float_cmp,
            reason = "spec H2-13.16: the attenuation flag is set when atten is not 1.0 exactly"
        )]
        if attenuation != 1.0 {
            field_mask |= SND_ATTENUATION;
        }
        if sound_num >= H2_MAX_SOUNDS_OLD {
            field_mask |= SND_OVERFLOW;
            sound_num = sound_num.wrapping_sub(H2_MAX_SOUNDS_OLD);
        }
        let centre = self.centre(ent);
        let number = i32::try_from(ent).unwrap_or(0);
        let datagram = &mut self.server.messages.datagram;
        datagram.write_byte(SVC_SOUND);
        datagram.write_byte(field_mask);
        if field_mask & SND_VOLUME != 0 {
            datagram.write_byte(volume);
        }
        if field_mask & SND_ATTENUATION != 0 {
            datagram.write_byte(float_to_int(attenuation * ATTENUATION_SCALE));
        }
        datagram.write_short((number << SOUND_CHANNEL_SHIFT) | channel);
        datagram.write_byte(sound_num);
        for c in centre.get() {
            datagram.write_coord(c);
        }
    }

    /// `stopsound(e, chan)` and `updatesoundpos(e, chan)`'s bytes (H2-13.16).
    pub(crate) fn hexen2_channel_sound_call(&mut self, sound: ChannelSound) {
        let ent = self.edict_of(self.vm.parm_raw(PARM0));
        let channel = float_to_int(self.vm.parm_float(PARM1));
        self.hexen2_channel_sound(ent, channel, sound);
    }

    /// `SV_StopSound` and `SV_UpdateSoundPos` of edict `ent`'s `channel` (H2-13.16).
    fn hexen2_channel_sound(&mut self, ent: usize, channel: i32, sound: ChannelSound) {
        let centre = self.centre(ent);
        let number = i32::try_from(ent).unwrap_or(0);
        let datagram = &mut self.server.messages.datagram;
        match sound {
            ChannelSound::Stop => datagram.write_byte(SVC_STOPSOUND),
            ChannelSound::Position => datagram.write_byte(SVC_SOUND_UPDATE_POS),
        }
        datagram.write_short((number << SOUND_CHANNEL_SHIFT) | channel);
        if sound == ChannelSound::Position {
            for c in centre.get() {
                datagram.write_coord(c);
            }
        }
    }

    /// `particle2`, `particle3` and `particle4`'s bytes, `SV_StartParticle2` to `4`
    /// (H2-13.16): the colour a short, the count and the effect bytes.
    pub(crate) fn hexen2_particles(&mut self, particles: Particles) {
        let org = self.vm.parm_vector(PARM0);
        let int = |call: &Self, n| float_to_int(call.vm.parm_float(n));
        let (message, color, effect, count) = match particles {
            Particles::Box => (SVC_PARTICLE2, PARM3, PARM4, PARM5),
            Particles::Cube | Particles::Ball => {
                let svc = if particles == Particles::Cube {
                    SVC_PARTICLE3
                } else {
                    SVC_PARTICLE4
                };
                (svc, PARM2, PARM3, PARM4)
            }
        };
        let (color, effect, count) = (int(self, color), int(self, effect), int(self, count));
        let dmin = self.vm.parm_vector(PARM1);
        let dmax = self.vm.parm_vector(PARM2);
        let radius = float_to_int(self.vm.parm_float(PARM1));
        let datagram = &mut self.server.messages.datagram;
        datagram.write_byte(message);
        for c in org {
            datagram.write_coord(c);
        }
        match particles {
            Particles::Box => {
                for f in dmin.into_iter().chain(dmax) {
                    datagram.write_float(f);
                }
            }
            Particles::Cube => {
                for b in dmin {
                    datagram.write_byte(float_to_int(b));
                }
            }
            Particles::Ball => datagram.write_byte(radius),
        }
        datagram.write_short(color);
        datagram.write_byte(count);
        datagram.write_byte(effect);
    }

    /// `rain_go(min, max, size, dir, color, count)`'s bytes, `PF_rain_go` (H2-13.16): the
    /// corner at the minimum's x and y and the maximum's z, the size, the direction's x and y
    /// as angles of their ints, the colour and count shorts.
    pub(crate) fn hexen2_rain(&mut self) {
        let [min_x, min_y, _] = self.vm.parm_vector(PARM0);
        let [_, _, max_z] = self.vm.parm_vector(PARM1);
        let e_size = self.vm.parm_vector(PARM2);
        let [dir_x, dir_y, _] = self.vm.parm_vector(PARM3);
        let color = float_to_int(self.vm.parm_float(PARM4));
        let count = float_to_int(self.vm.parm_float(PARM5));
        let datagram = &mut self.server.messages.datagram;
        datagram.write_byte(SVC_RAINEFFECT);
        for c in [min_x, min_y, max_z].into_iter().chain(e_size) {
            datagram.write_coord(c);
        }
        for angle in [dir_x, dir_y] {
            datagram.write_angle(int_to_float(float_to_int(angle)));
        }
        datagram.write_short(color);
        datagram.write_short(count);
    }

    /// `particleexplosion(org, color, radius, counter)`'s bytes, `PF_particleexplosion`
    /// (H2-13.16): three shorts of the ints.
    pub(crate) fn hexen2_particle_explosion(&mut self) {
        let org = self.vm.parm_vector(PARM0);
        let shorts = [PARM1, PARM2, PARM3].map(|n| float_to_int(self.vm.parm_float(n)));
        let datagram = &mut self.server.messages.datagram;
        datagram.write_byte(SVC_PARTICLE_EXPLOSION);
        for c in org {
            datagram.write_coord(c);
        }
        for s in shorts {
            datagram.write_short(s);
        }
    }

    /// `doWhiteFlash()`'s bytes, `PF_doWhiteFlash` (H2-13.16): `svc_stufftext` of `"wf\n"` to
    /// the reliable datagram.
    pub(crate) fn hexen2_white_flash(&mut self) {
        let reliable = &mut self.server.messages.reliable_datagram;
        reliable.write_byte(SVC_STUFFTEXT);
        reliable.write_string(WHITE_FLASH);
    }

    /// `setclass(e, class)`'s part beyond the field, `PF_setclass` (H2-29.3): a client's slot is
    /// sent `svc_stufftext` and "`playerclass %i\n`" of the class, `Host_ClientCommands`, and
    /// takes the class, "`client->playerclass = newclass;`"; any other edict is left alone.
    pub(crate) fn hexen2_setclass(&mut self) {
        let n = self.edict_of(self.vm.parm_raw(PARM0));
        let class = self.vm.parm_float(PARM1);
        let text = format!("playerclass {}\n", float_to_int(class));
        if let Some(client) = self.server.clients.of_edict_mut(n) {
            client.message.write_byte(SVC_STUFFTEXT);
            client.message.write_string(text.as_bytes());
            client.stuff_bot(text.as_bytes());
            if let Some(hexen2) = match client.lifecycle_mut() {
                Lifecycle::Hexen2(client) => Some(&mut **client),
                Lifecycle::Quake(_) | Lifecycle::QuakeWorld(_) => None,
            } {
                hexen2.playerclass = class;
            }
        }
    }

    /// `plaque_draw(to, index)`'s bytes, `PF_plaque_draw` (H2-13.16): `svc_plaque` and the
    /// index as a short to the buffer `to` names.
    pub(crate) fn hexen2_plaque(&mut self) {
        let index = float_to_int(self.vm.parm_float(PARM1));
        if let Some(message) = self.write_dest() {
            message.write_byte(SVC_PLAQUE);
            message.write_short(index);
        }
    }

    /// `lightstylestatic(style, value)`'s bytes, `PF_lightstylestatic` (H2-13.16): the style
    /// `qc-builtins` set, to each client once the server is active.
    pub(crate) fn hexen2_lightstyle_static(&mut self) {
        let engine = self.server.builtins.engine();
        if !engine.server_active {
            return;
        }
        let style = float_to_int(self.vm.parm_float(PARM0));
        let value = usize::try_from(style)
            .ok()
            .and_then(|n| engine.lightstyles.get(n))
            .and_then(Option::clone)
            .unwrap_or_default();
        for client in self.server.clients.iter_mut() {
            if client.is_active() || client.is_spawned() {
                client.message.write_byte(SVC_LIGHTSTYLE);
                client.message.write_byte(style);
                client.message.write_string(value.as_bytes());
            }
        }
    }

    /// `ambientsound(pos, samp, vol, atten)`'s bytes, `PF_ambientsound` under protocol 19
    /// (H2-13.16): the sound's entry a short.
    pub(crate) fn hexen2_ambientsound(&mut self) {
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
        let signon = &mut self.server.messages.signon;
        signon.write_byte(SVC_SPAWNSTATICSOUND);
        for c in pos {
            signon.write_coord(c);
        }
        signon.write_short(sound_num);
        signon.write_byte(float_to_int(vol * VOLUME_SCALE));
        signon.write_byte(float_to_int(atten * ATTENUATION_SCALE));
    }

    /// `makestatic(e)`'s bytes, `PF_makestatic` (H2-13.16), read before `qc-builtins` frees the
    /// edict: the model's entry a short, the frame, colormap and skin, then the scale,
    /// drawflags and abslight bytes, then each axis's coordinate and angle.
    ///
    /// # Errors
    ///
    /// None: Hexen II's `SV_ModelIndex` is no error (H2-13.9).
    pub(crate) fn hexen2_static_bytes(&mut self) -> Result<Vec<u8>, RunError> {
        let ent = self.edict_of(self.vm.parm_raw(PARM0));
        let model = self.string_text(self.entity_raw(ent, "model"));
        let modelindex = self.model_index(&model)?;
        let byte = |call: &Self, name| float_to_int(call.float(ent, name));
        let scaled = |call: &Self, name, steps: f64| {
            double_to_int(f64::from(call.float(ent, name)) * steps) & BYTE
        };
        let mut msg = self
            .server
            .messages
            .message(super::H2_NET_MAXMESSAGE, Overflow::Fatal);
        msg.write_byte(SVC_SPAWNSTATIC);
        msg.write_short(modelindex);
        for value in [
            byte(self, "frame"),
            byte(self, "colormap"),
            byte(self, "skin"),
            scaled(self, "scale", SCALE_STEPS),
            byte(self, "drawflags"),
            scaled(self, "abslight", ABSLIGHT_STEPS),
        ] {
            msg.write_byte(value);
        }
        for (o, a) in self
            .vector(ent, "origin")
            .get()
            .into_iter()
            .zip(self.angles(ent, "angles"))
        {
            msg.write_coord(o);
            msg.write_angle(a);
        }
        Ok(msg.take())
    }

    /// `starteffect`'s message once `qc-builtins` has taken the slot its return names
    /// (H2-13.17).
    ///
    /// # Errors
    ///
    /// `SV_SendEffect: bad type` for a type `SV_ParseEffect` called bad.
    pub(crate) fn hexen2_start_effect(&mut self) -> Result<(), RunError> {
        let returned = self
            .vm
            .machine_view()
            .global(i32::from(PROGS_OFS_RETURN))
            .map_or(0.0, Slot::as_f32);
        let effects = &self.server.builtins.engine().effects;
        let Some((slot, effect)) = effects
            .returned(returned)
            .and_then(|slot| effects.effect(slot).map(|effect| (slot, effect)))
        else {
            return Ok(());
        };
        self.hexen2_send_effect(slot, effect)
    }

    /// `endeffect(e, slot)`'s bytes, `PF_endeffect` (H2-13.17): `svc_end_effect` and the
    /// slot to the reliable datagram, once `qc-builtins` has freed a taken slot.
    pub(crate) fn hexen2_end_effect(&mut self) {
        let slot = float_to_int(self.vm.parm_float(PARM1));
        let reliable = &mut self.server.messages.reliable_datagram;
        reliable.write_byte(SVC_END_EFFECT);
        reliable.write_byte(slot);
    }

    /// `SV_UpdateEffects (&host_client->message)` (H2-13.17): every effect held, in slot
    /// order, for a client's spawn message.
    ///
    /// # Errors
    ///
    /// `SV_SendEffect: bad type` for a slot holding a type `SV_ParseEffect` called bad.
    pub(crate) fn hexen2_update_effects(&self) -> Result<Vec<u8>, RunError> {
        let mut bytes = Vec::new();
        for (slot, effect) in self.server.builtins.engine().effects.held() {
            let Some(params) = effect.params() else {
                return Err(self.bad_effect());
            };
            bytes.extend(self.hexen2_effect_bytes(slot, effect.kind(), params));
        }
        Ok(bytes)
    }

    /// `PR_RunError ("%s: bad type", __thisfunc__)` of `SV_SendEffect`.
    fn bad_effect(&self) -> RunError {
        self.vm.run_error(ErrorKind::Builtin {
            message: "SV_SendEffect: bad type".to_owned(),
        })
    }

    /// `SV_SendEffect (&sv.reliable_datagram, idx)` (H2-13.17): `svc_start_effect`, the slot,
    /// the type and the effect's fields, to the reliable datagram; or with `sv_ce_scale` above
    /// 0, for a kind tested, to each active client within the kind's distance times the scale
    /// whose own datagram holds no more than `sv_ce_max_size` when that is above 0.
    fn hexen2_send_effect(&mut self, slot: EffectSlot, effect: Effect) -> Result<(), RunError> {
        let Some(params) = effect.params() else {
            return Err(self.bad_effect());
        };
        let cvars = &self.server.builtins.engine().cvars;
        let ce_scale = cvars.value("sv_ce_scale").unwrap_or(0.0);
        let max_size = cvars.value("sv_ce_max_size").unwrap_or(0.0);
        let bytes = self.hexen2_effect_bytes(slot, effect.kind(), params);
        let test = effect.test().filter(|_| ce_scale > 0.0);
        match test {
            None => self.server.messages.reliable_datagram.write_bytes(&bytes),
            Some((origin, distance)) => {
                let reach = distance * ce_scale;
                let reach = reach * reach;
                let active: Vec<ClientId> = self
                    .server
                    .clients
                    .iter()
                    .filter(|(_, client)| client.is_active())
                    .map(|(id, _)| id)
                    .collect();
                for id in active {
                    let [x, y, z] = self.vector(id.edict(), "origin").get();
                    let [dx, dy, dz] = [x - origin[0], y - origin[1], z - origin[2]];
                    if dx * dx + dy * dy + dz * dz > reach {
                        continue;
                    }
                    let Some(hexen2) = self.server.clients.get_mut(id).and_then(|slot| match slot
                        .lifecycle_mut()
                    {
                        Lifecycle::Hexen2(client) => Some(&mut **client),
                        Lifecycle::Quake(_) | Lifecycle::QuakeWorld(_) => None,
                    }) else {
                        continue;
                    };
                    #[expect(
                        clippy::cast_precision_loss,
                        reason = "spec H2-13.17: C compares the int cursize with the float cvar"
                    )]
                    let size = hexen2.datagram.bytes().len() as f32;
                    if max_size > 0.0 && size > max_size {
                        continue;
                    }
                    hexen2.datagram.write_bytes(&bytes);
                }
            }
        }
        Ok(())
    }

    /// `SV_SendEffect`'s bytes of `params` in slot `slot`, type `kind` (H2-13.17).
    fn hexen2_effect_bytes(&self, slot: EffectSlot, kind: u8, params: EffectParams) -> Vec<u8> {
        let mut msg = self
            .server
            .messages
            .message(super::H2_NET_MAXMESSAGE, Overflow::Fatal);
        let msg = &mut msg;
        msg.write_byte(SVC_START_EFFECT);
        msg.write_byte(i32::try_from(slot.index()).unwrap_or(0));
        msg.write_byte(i32::from(kind));
        let coords = |msg: &mut Message, v: [f32; 3]| {
            for c in v {
                msg.write_coord(c);
            }
        };
        let floats = |msg: &mut Message, v: [f32; 3]| {
            for f in v {
                msg.write_float(f);
            }
        };
        match params {
            EffectParams::Rain {
                min_org,
                max_org,
                e_size,
                dir,
                color,
                count,
                wait,
            } => {
                for v in [min_org, max_org, e_size, dir] {
                    coords(msg, v);
                }
                msg.write_short(color);
                msg.write_short(count);
                msg.write_float(wait);
            }
            EffectParams::Snow {
                min_org,
                max_org,
                flags,
                dir,
                count,
            } => {
                coords(msg, min_org);
                coords(msg, max_org);
                msg.write_byte(flags);
                coords(msg, dir);
                msg.write_byte(count);
            }
            EffectParams::Fountain {
                pos,
                angle,
                movedir,
                color,
                count,
            } => {
                coords(msg, pos);
                for a in angle {
                    msg.write_angle(a);
                }
                coords(msg, movedir);
                msg.write_short(color);
                msg.write_byte(count);
            }
            EffectParams::Quake { origin, radius } => {
                coords(msg, origin);
                msg.write_float(radius);
            }
            EffectParams::Smoke {
                origin,
                velocity,
                framelength,
                frame,
            } => {
                coords(msg, origin);
                floats(msg, velocity);
                msg.write_float(framelength);
                // "smoke frame is a mission pack thing only": protocol 19 sends it.
                msg.write_float(frame);
            }
            EffectParams::Burst { origin } => coords(msg, origin),
            EffectParams::GravityWell {
                origin,
                color,
                lifetime,
            } => {
                coords(msg, origin);
                msg.write_short(color);
                msg.write_float(lifetime);
            }
            EffectParams::TeleporterBody {
                origin,
                velocity,
                skin,
            } => {
                coords(msg, origin);
                floats(msg, velocity);
                msg.write_float(skin);
            }
            EffectParams::Missile {
                origin,
                velocity,
                angle,
                avelocity,
            } => {
                coords(msg, origin);
                for v in [velocity, angle, avelocity] {
                    floats(msg, v);
                }
            }
            EffectParams::Chunk {
                origin,
                kind,
                src_vel,
                count,
            } => {
                coords(msg, origin);
                msg.write_byte(i32::from(kind));
                coords(msg, src_vel);
                msg.write_byte(i32::from(count));
            }
        }
        msg.take()
    }
}

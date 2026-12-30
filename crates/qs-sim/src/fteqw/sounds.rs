// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_send.c, SV_SoundMulticast, SV_StartSound, SVQ1_StartSound
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_sound, PF_pointsound, PF_StopSound, PF_localsound_qex, PF_ambientsound, PF_ambientsound_Internal
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_user.c, SV_SendClientPrespawnInfo

//! The sounds that FTEQW's server starts (FTEBI-26).

use qc_builtins::engine_state::Precache;
use qc_builtins::fte::Function;
use qc_builtins::userinfo::atoi;
use qc_edict::EdictNumber;
use qc_progs::Game;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::{float_to_int, int_to_float};
use qs_units::Vec3;

use super::client_program::ClientSound;
use super::map::MapCall;
use super::sending::{Audience, Delivery, Ears, Followers, Reach, Shared};
use super::world::Solidity;
use crate::HALF;
use crate::builtins::{PARM3, PARM4, PARM5, PARM6, PARM7};
use crate::messages::builtins::SoundStart;
use crate::messages::{
    ATTENUATION_SCALE, H2_MAX_SOUNDS_OLD, Message, SOUND_CHANNEL_SHIFT, VOLUME_SCALE,
};
use crate::protocol::{
    DEFAULT_SOUND_PACKET_VOLUME, SND_ATTENUATION, SND_LARGEENTITY, SND_LARGESOUND, SND_VOLUME,
    SVC_SOUND, SVC_SPAWNSTATICSOUND, SVC_SPAWNSTATICSOUND2, hexen2::SND_OVERFLOW, quakeworld,
};
use crate::reading::Reader;
use crate::server::ServerCall;

/// `svcfte_soundextended`: a sound that QuakeWorld's own message has no room for.
pub(super) const SVC_SOUND_EXTENDED: i32 = 55;
/// `svcfte_spawnstaticsound2`.
pub(super) const SVC_STATIC_SOUND_EXTENDED: i32 = 94;

/// `FTESND_*`: what else a sound's message has.
const SND_MOREFLAGS: i32 = 1 << 2;
const SND_TIMEOFS: i32 = 1 << 6;
const SND_PITCHADJ: i32 = 1 << 7;
const SND_VELOCITY: i32 = 1 << 8;
/// How far a sound's own flags are above the ones that say what the message has.
const FLAGS_SHIFT: u32 = 8;

/// `CF_*`: how a sound is played.
const RELIABLE: i32 = 1;
const FORCE_LOOP: i32 = 2;
const NO_SPACIALISE: i32 = 4;
const NO_REVERB: i32 = 32;
const FOLLOW: i32 = 64;
const NO_REPLACE: i32 = 128;
const UNICAST: i32 = 256;
const SEND_VELOCITY: i32 = 512;
/// The ones that the client is told, `CF_NETWORKED`.
const NETWORKED: i32 = NO_SPACIALISE | NO_REVERB | FORCE_LOOP | FOLLOW | NO_REPLACE;

/// From these up, a sound's one short does not hold its entity and channel.
const LARGE_ENTITY: i32 = 8192;
const QUAKEWORLD_ENTITY: i32 = 2048;
const LARGE_CHANNEL: i32 = 8;
const MOST_CHANNELS: i32 = 255;
/// QuakeWorld's channel bit that asks for a reliable message, and what the bits about it are.
const QUAKEWORLD_RELIABLE: i32 = 8;
const LOW_CHANNEL: i32 = 7;
const HIGH_CHANNEL: i32 = !15;
/// An attenuation from here up is one that a developer is told of.
const LOUDEST_FADE: f32 = 4.0;
/// A pitch in hundredths, and a time in thousandths of a second.
const PERCENT: f32 = 0.01;
const PITCH_SCALE: f32 = 100.0;
const TIME_SCALE: i32 = 1000;
const SPEED_SCALE: f32 = 8.0;
const SHORTEST: i32 = -32768;
const LONGEST: i32 = 32767;
const FASTEST: f32 = 32767.0;
const BYTE: f32 = 255.0;

/// What of a sound is not in id's.
#[derive(Clone, Copy, Debug, Default)]
struct Playing {
    /// `CF_*`.
    flags: i32,
    /// How fast it is played, where 0 and 1 are both as it was recorded.
    rate: f32,
    /// How many seconds from its start it is played from: `startsoundcontext_s` keeps a whole
    /// number of them.
    offset: i32,
}

/// A sound that is about to be sent.
#[derive(Clone, Copy, Debug)]
struct Sent {
    entity: usize,
    channel: i32,
    /// Its place in the list, 0 to stop what plays.
    number: usize,
    volume: i32,
    attenuation: f32,
    place: Vec3,
    velocity: Vec3,
    playing: Playing,
}

/// What `SV_StartSound` is given.
#[derive(Clone, Copy, Debug)]
struct Start<'a> {
    entity: usize,
    channel: i32,
    /// `None` to stop what plays.
    sample: Option<&'a [u8]>,
    volume: i32,
    attenuation: f32,
    playing: Playing,
}

impl Sent {
    /// `field_mask` of `SV_SoundMulticast`.
    fn mask(&self) -> i32 {
        let has = |is_so: bool, bit: i32| if is_so { bit } else { 0 };
        #[expect(
            clippy::float_cmp,
            reason = "spec FTEBI-26.4: FTE tests the attenuation and the rate for exactly 1"
        )]
        let (is_faded, is_pitched) = (
            self.attenuation != 1.0,
            self.playing.rate != 0.0 && self.playing.rate != 1.0,
        );
        let entity = i32::try_from(self.entity).unwrap_or(i32::MAX);
        let mask = (self.playing.flags & NETWORKED) << FLAGS_SHIFT
            | has(self.volume != DEFAULT_SOUND_PACKET_VOLUME, SND_VOLUME)
            | has(is_faded, SND_ATTENUATION)
            | has(
                entity >= LARGE_ENTITY || self.channel >= LARGE_CHANNEL,
                SND_LARGEENTITY,
            )
            | has(self.number > usize::from(u8::MAX), SND_LARGESOUND)
            | has(is_pitched, SND_PITCHADJ)
            | has(self.playing.offset != 0, SND_TIMEOFS)
            | has(!self.velocity.is_zero(), SND_VELOCITY);
        mask | has(mask > i32::from(u8::MAX), SND_MOREFLAGS)
    }

    /// The bytes of a message that say how loud the sound is and how it fades.
    fn loudness(&self) -> Vec<u8> {
        let mask = self.mask();
        let mut loudness = Vec::new();
        if mask & SND_VOLUME != 0 {
            loudness.push(low(self.volume));
        }
        if mask & SND_ATTENUATION != 0 {
            let faded = float_to_int((self.attenuation * ATTENUATION_SCALE).clamp(0.0, BYTE));
            loudness.push(low(faded));
        }
        loudness
    }

    /// The channel and the entity in one number.
    fn packed(&self) -> i32 {
        let entity = i32::try_from(self.entity).unwrap_or(0);
        (entity << SOUND_CHANNEL_SHIFT) | self.channel
    }

    /// The parts of a message that can say everything of a sound, after its number.
    fn write_extended(&self, message: &mut Message) {
        let mask = self.mask();
        let number = i32::try_from(self.number).unwrap_or(0);
        message.write_byte(mask);
        if mask & SND_MOREFLAGS != 0 {
            message.write_uint64(u64::from((mask >> FLAGS_SHIFT).cast_unsigned()));
        }
        message.write_bytes(&self.loudness());
        if mask & SND_PITCHADJ != 0 {
            let pitch = (self.playing.rate * PITCH_SCALE).clamp(1.0, BYTE);
            message.write_byte(float_to_int(pitch));
        }
        if mask & SND_TIMEOFS != 0 {
            let time = self.playing.offset.saturating_mul(TIME_SCALE);
            message.write_short(time.clamp(SHORTEST, LONGEST));
        }
        if mask & SND_VELOCITY != 0 {
            for speed in self.velocity.get() {
                let speed = (speed * SPEED_SCALE).clamp(-FASTEST, FASTEST);
                message.write_short(float_to_int(speed));
            }
        }
        if mask & SND_LARGEENTITY != 0 {
            message.write_entity(self.entity);
            message.write_byte(self.channel);
        } else {
            message.write_short(self.packed());
        }
        if mask & SND_LARGESOUND != 0 {
            message.write_short(number);
        } else {
            message.write_byte(number);
        }
        message.write_place(self.place);
    }
}

/// The low byte of a number, which is all that `MSG_WriteByte` writes.
const fn low(value: i32) -> u8 {
    let [low, ..] = value.to_le_bytes();
    low
}

impl Reader<'_> {
    /// `CLNQ_ParseStartSoundPacket`: what [`Sent::write_extended`] writes, which is a sound without
    /// its name and the number that the name has in the server's list.
    pub(super) fn sound(&mut self) -> (usize, ClientSound) {
        let mut mask = u64::from(self.byte_u8());
        let has = |mask: u64, bit: i32| mask & u64::from(bit.cast_unsigned()) != 0;
        if has(mask, SND_MOREFLAGS) {
            mask |= self.uint64().wrapping_shl(FLAGS_SHIFT);
        }
        let volume = if has(mask, SND_VOLUME) {
            int_to_float(self.byte()) / VOLUME_SCALE
        } else {
            1.0
        };
        let attenuation = if has(mask, SND_ATTENUATION) {
            int_to_float(self.byte()) / ATTENUATION_SCALE
        } else {
            1.0
        };
        let rate = if has(mask, SND_PITCHADJ) {
            int_to_float(self.byte()) / PITCH_SCALE
        } else {
            1.0
        };
        let offset = if has(mask, SND_TIMEOFS) {
            int_to_float(self.short()) / int_to_float(TIME_SCALE)
        } else {
            0.0
        };
        let velocity = if has(mask, SND_VELOCITY) {
            let mut part = || int_to_float(self.short()) / SPEED_SCALE;
            Vec3::new(part(), part(), part())
        } else {
            Vec3::ZERO
        };
        let (entity, channel) = if has(mask, SND_LARGEENTITY) {
            let entity = usize::try_from(self.entity()).unwrap_or(0);
            (entity, self.byte())
        } else {
            let packed = self.short();
            let entity = usize::try_from(packed >> SOUND_CHANNEL_SHIFT).unwrap_or(usize::MAX);
            (entity, packed & LOW_CHANNEL)
        };
        let number = if has(mask, SND_LARGESOUND) {
            usize::from(self.unsigned_short())
        } else {
            usize::from(self.byte_u8())
        };
        let [first, second, ..] = mask.wrapping_shr(FLAGS_SHIFT).to_le_bytes();
        let sound = ClientSound {
            entity: EdictNumber::new(entity),
            channel,
            name: Vec::new(),
            place: Some(self.coords()),
            velocity,
            volume,
            attenuation,
            rate,
            flags: i32::from(u16::from_le_bytes([first, second])) & NETWORKED,
            offset,
        };
        (number, sound)
    }
}

impl ServerCall<'_, '_, '_> {
    /// The message of a sound (FTEBI-26.4).
    fn sound_message(&self, sound: &Sent) -> Vec<u8> {
        let mask = sound.mask();
        let entity = i32::try_from(sound.entity).unwrap_or(0);
        let number = i32::try_from(sound.number).unwrap_or(0);
        let packed = sound.packed();
        let is_plain = sound.channel < LARGE_CHANNEL
            && entity < QUAKEWORLD_ENTITY
            && mask & !(SND_VOLUME | SND_ATTENUATION) == 0;
        let loudness = sound.loudness();
        self.message_of(|message| match self.game() {
            Game::Quake => {
                message.write_byte(SVC_SOUND);
                sound.write_extended(message);
            }
            Game::Hexen2 => {
                let over = number.saturating_sub(H2_MAX_SOUNDS_OLD);
                let (number, more) = if over < 0 {
                    (number, 0)
                } else {
                    (over, SND_OVERFLOW)
                };
                message.write_byte(SVC_SOUND);
                message.write_byte(mask & (SND_VOLUME | SND_ATTENUATION) | more);
                message.write_bytes(&loudness);
                message.write_short(packed);
                message.write_byte(number);
                message.write_place(sound.place);
            }
            Game::QuakeWorld if is_plain => {
                let mut packed = packed;
                if mask & SND_VOLUME != 0 {
                    packed |= quakeworld::SND_VOLUME;
                }
                if mask & SND_ATTENUATION != 0 {
                    packed |= quakeworld::SND_ATTENUATION;
                }
                message.write_byte(SVC_SOUND);
                message.write_short(packed);
                message.write_bytes(&loudness);
                message.write_byte(number);
                message.write_place(sound.place);
            }
            Game::QuakeWorld => {
                message.write_byte(SVC_SOUND_EXTENDED);
                sound.write_extended(message);
            }
        })
    }

    /// `SVQ1_StartSound` with no place of its own (FTEBI-26.2).
    fn sound_of_entity(&mut self, mut start: Start<'_>) -> Result<(), RunError> {
        let n = start.entity;
        let middle = |call: &Self| {
            let size = call.size_of(n);
            call.vector(n, "origin") + (size.mins() + size.maxs()) * HALF
        };
        let place = match (self.solidity(n), self.game()) {
            (Solidity::Bsp | Solidity::BspTrigger, _) => {
                start.playing.flags |= RELIABLE;
                middle(self)
            }
            (_, Game::QuakeWorld) => self.vector(n, "origin"),
            (_, Game::Quake | Game::Hexen2) => middle(self),
        };
        let velocity = if start.playing.flags & SEND_VELOCITY == 0 {
            Vec3::ZERO
        } else {
            self.vector(n, "velocity")
        };
        self.sound_at(&start, place, velocity)
    }

    /// `SV_StartSound` (FTEBI-26.1, FTEBI-26.3).
    fn sound_at(&mut self, start: &Start<'_>, place: Vec3, velocity: Vec3) -> Result<(), RunError> {
        if start.volume < 0 || start.volume > DEFAULT_SOUND_PACKET_VOLUME {
            let told = format!("SV_StartSound: volume = {}", start.volume);
            return self.con_printf(told.as_bytes());
        }
        if start.attenuation < 0.0 || start.attenuation >= LOUDEST_FADE {
            let told = format!("SV_StartSound: attenuation = {:.6}", start.attenuation);
            self.con_dprintf(told.as_bytes())?;
        }
        if !(0..=MOST_CHANNELS).contains(&start.channel) {
            let told = format!("SV_StartSound: channel = {}", start.channel);
            return self.con_printf(told.as_bytes());
        }
        let mut is_reliable = start.playing.flags & RELIABLE != 0;
        let number = match start.sample {
            None => 0,
            Some(b"") => return Ok(()),
            Some(sample) => {
                let Some(found) = self.sound_number(sample)? else {
                    return Ok(());
                };
                is_reliable |= found.is_late;
                found.number
            }
        };
        let reach = if start.playing.flags & UNICAST != 0 {
            Reach::One(Followers::Too)
        } else if is_reliable
            || self.setting_named("sv_phs", 1.0) == 0.0
            || start.attenuation == 0.0
        {
            Reach::All
        } else {
            Reach::Heard(place, Ears::Origin)
        };
        let sound = Sent {
            entity: start.entity,
            channel: start.channel,
            number,
            volume: start.volume,
            attenuation: start.attenuation,
            place,
            velocity,
            playing: start.playing,
        };
        let message = self.sound_message(&sound);
        let audience = Audience {
            reach,
            delivery: if is_reliable || self.is_on("sv_reliable_sound") {
                Delivery::Reliable
            } else {
                Delivery::Datagram
            },
            dimensions: self.dimension(start.entity, "dimension_seen"),
        };
        for id in self.clients_of(&audience) {
            let wish = self.userinfo(id.info_slot()).value_for_key(b"rsnd");
            let delivery = match (is_reliable, wish.is_empty(), atoi(&wish)) {
                (true, _, _) | (_, true, _) => audience.delivery,
                (_, _, 0) => Delivery::Datagram,
                _ => Delivery::Reliable,
            };
            self.send(id, delivery, &message)?;
        }
        Ok(())
    }

    /// A sound that the engine starts, or one of the program's that asks for no more than id's
    /// builtin.
    pub(crate) fn start_sound_fteqw(&mut self, sound: &SoundStart) -> Result<(), RunError> {
        self.sound_of_entity(Start {
            entity: sound.entity.index(),
            channel: sound.channel,
            sample: Some(&sound.sample),
            volume: sound.volume,
            attenuation: sound.attenuation,
            playing: Playing::default(),
        })
    }
}

impl MapCall<'_, '_, '_> {
    /// Answers `function` when it is one that starts a sound or stops one.
    pub(super) fn sound(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::Sound => self.start(),
            Function::Pointsound => self.start_at_point(),
            Function::StopSound => self.stop(),
            Function::LocalsoundQex => self.start_for_one(),
            Function::Ambientsound => self.ambient(),
            _ => return None,
        })
    }

    /// A parameter that a call may leave out.
    pub(super) fn optional(&mut self, n: u16) -> Result<Option<f32>, RunError> {
        if self.call().argc() > n {
            self.number_of(n).map(Some)
        } else {
            Ok(None)
        }
    }

    /// `PF_sound` (FTEBI-26.5).
    fn start(&mut self) -> Result<(), RunError> {
        let entity = self.entity(0)?;
        let mut channel = float_to_int(self.number_of(1)?);
        let sample = self.text(2)?;
        let volume = float_to_int(self.number_of(PARM3)? * VOLUME_SCALE);
        let attenuation = self.number_of(PARM4)?;
        let rate = self.optional(PARM5)?.map_or(0.0, |pitch| pitch * PERCENT);
        let flags = match (self.optional(PARM6)?, self.world().game()) {
            (Some(flags), _) => {
                channel = channel.max(0);
                float_to_int(flags)
            }
            (None, Game::QuakeWorld) => {
                let asked = channel;
                channel = asked & LOW_CHANNEL | (asked & HIGH_CHANNEL) >> 1;
                if asked & QUAKEWORLD_RELIABLE == 0 {
                    0
                } else {
                    RELIABLE
                }
            }
            (None, Game::Quake | Game::Hexen2) => 0,
        };
        let offset = self.optional(PARM7)?.map_or(0, float_to_int);
        if volume < 0 {
            return Ok(());
        }
        self.world().sound_of_entity(Start {
            entity,
            channel,
            sample: Some(&sample),
            volume: volume.min(DEFAULT_SOUND_PACKET_VOLUME),
            attenuation,
            playing: Playing {
                flags,
                rate,
                offset,
            },
        })
    }

    /// `PF_pointsound`: a sound at a place, of the world.
    fn start_at_point(&mut self) -> Result<(), RunError> {
        let place = self.point(0)?;
        let sample = self.text(1)?;
        let volume = (self.number_of(2)? * VOLUME_SCALE).min(BYTE);
        let attenuation = self.number_of(PARM3)?;
        let rate = self.optional(PARM4)?.map_or(0.0, |pitch| pitch * PERCENT);
        let start = Start {
            entity: EdictNumber::WORLD.index(),
            channel: 0,
            sample: Some(&sample),
            volume: float_to_int(volume),
            attenuation,
            playing: Playing {
                rate,
                ..Playing::default()
            },
        };
        self.world().sound_at(&start, place, Vec3::ZERO)
    }

    /// `PF_StopSound`: the sound with no number ends what an entity plays on a channel.
    fn stop(&mut self) -> Result<(), RunError> {
        let start = Start {
            entity: self.entity(0)?,
            channel: float_to_int(self.number_of(1)?),
            sample: None,
            volume: 1,
            attenuation: 0.0,
            playing: Playing {
                flags: RELIABLE,
                ..Playing::default()
            },
        };
        self.world().sound_of_entity(start)
    }

    /// `PF_localsound_qex` (FTEBI-26.7).
    fn start_for_one(&mut self) -> Result<(), RunError> {
        let entity = self.entity(0)?;
        let sample = self.text(1)?;
        let mut world = self.world();
        let Some(id) = world.client_of(entity) else {
            return world.con_printf(b"tried to localsound to a non-client\n");
        };
        if !world
            .server
            .clients
            .get(id)
            .is_some_and(|slot| slot.is_in_use())
        {
            return Ok(());
        }
        let start = Start {
            entity,
            channel: 0,
            sample: Some(&sample),
            volume: DEFAULT_SOUND_PACKET_VOLUME,
            attenuation: 0.0,
            playing: Playing {
                flags: UNICAST | RELIABLE | NO_REVERB | NO_SPACIALISE,
                rate: 1.0,
                offset: 0,
            },
        };
        let place = world.vector(entity, "origin");
        let told = world.global("msg_entity");
        let value = world.value_of(entity);
        world.set_global("msg_entity", Slot::from_i32(value));
        let done = world.sound_at(&start, place, Vec3::ZERO);
        world.set_global("msg_entity", told);
        done
    }

    /// `PF_ambientsound` (FTEBI-26.8).
    fn ambient(&mut self) -> Result<(), RunError> {
        let place = self.point(0)?;
        let sample = self.text(1)?;
        let volume =
            float_to_int(self.number_of(2)? * VOLUME_SCALE).clamp(0, DEFAULT_SOUND_PACKET_VOLUME);
        let attenuation = self.number_of(PARM3)? * ATTENUATION_SCALE;
        let mut world = self.world();
        let name = String::from_utf8_lossy(&sample).into_owned();
        let engine = world.server.builtins.engine();
        let number = engine.precache_index(Precache::Sound, &name);
        let Some(number) = number.filter(|number| *number > 0) else {
            let told = [b"no precache: ", sample.as_slice(), b"\n"].concat();
            return world.con_printf(&told);
        };
        let is_large = number > usize::from(u8::MAX);
        let game = world.game();
        match game {
            Game::Quake if is_large && world.server.messages.protocol.is_netquake() => {
                return Ok(());
            }
            Game::Quake | Game::QuakeWorld | Game::Hexen2 => {}
        }
        let short = i32::try_from(number).unwrap_or(0);
        let message = world.message_of(|message| {
            match (game, is_large) {
                (Game::Hexen2, _) | (_, false) => message.write_byte(SVC_SPAWNSTATICSOUND),
                (Game::Quake, true) => message.write_byte(SVC_SPAWNSTATICSOUND2),
                (Game::QuakeWorld, true) => {
                    message.write_byte(SVC_STATIC_SOUND_EXTENDED);
                    message.write_byte(1);
                }
            }
            message.write_place(place);
            match (game, is_large) {
                (Game::Hexen2, _) | (Game::Quake, true) => message.write_short(short),
                (Game::QuakeWorld, true) => message.write_uleb128(number),
                (Game::Quake | Game::QuakeWorld, false) => message.write_byte(short),
            }
            message.write_byte(volume);
            message.write_byte(float_to_int(attenuation.clamp(0.0, BYTE)));
        });
        world.share(Shared::Init, &message)
    }
}

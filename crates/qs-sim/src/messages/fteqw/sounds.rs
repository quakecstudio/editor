// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_send.c, SV_SoundMulticast, SV_StartSound, SVQ1_StartSound
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_sound, PF_pointsound, PF_StopSound, PF_localsound_qex, PF_ambientsound, PF_ambientsound_Internal
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_user.c, SV_SendClientPrespawnInfo

//! The sounds that FTEQW's server starts (FTEBI-26).

use qc_builtins::engine_state::{MessageDest, Precache};
use qc_builtins::fte::Function;
use qc_builtins::info::InfoTable;
use qc_progs::Game;
use qc_vm::RunError;
use qc_vm::convert::float_to_int;
use qs_units::Vec3;

use super::Delivery;
use super::sending::{Audience, Ears, Followers, Reach};
use super::waiting::Subject;
use crate::builtins::{PARM0, PARM1, PARM2, PARM3, PARM4, PARM5, PARM6, PARM7};
use crate::collision::Solid;
use crate::messages::builtins::SoundStart;
use crate::messages::{ATTENUATION_SCALE, Message, SOUND_CHANNEL_SHIFT, VOLUME_SCALE};
use crate::protocol::fteqw::{
    SND_FLAGS_SHIFT, SND_MOREFLAGS, SND_PITCHADJ, SND_TIMEOFS, SND_VELOCITY, SOUND_CENTRED,
    SOUND_DRY, SOUND_FOR_ONE, SOUND_RELIABLE, SOUND_SENDS_VELOCITY, SOUND_TOLD, SVC_SOUND_EXTENDED,
    SVC_STATIC_SOUND_EXTENDED,
};
use crate::protocol::{
    DEFAULT_SOUND_PACKET_VOLUME, SND_ATTENUATION, SND_LARGEENTITY, SND_LARGESOUND, SND_VOLUME,
    SVC_SOUND, SVC_SPAWNSTATICSOUND, SVC_SPAWNSTATICSOUND2, hexen2, quakeworld,
};
use crate::server::ServerCall;
use crate::user_commands::atoi;

/// From these up, a sound's one short does not hold its entity and channel.
const LARGE_ENTITY: i32 = 8192;
const QUAKEWORLD_ENTITY: i32 = 2048;
/// The same for Hexen II's, whose short has a sign.
const HEXEN2_ENTITY: i32 = 4096;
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
/// From this number up Hexen II's message has the number less this, and a bit that says so.
const HEXEN2_SOUNDS: usize = 256;
/// From this number up Hexen II's message has no room for it.
const HEXEN2_MOST_SOUNDS: usize = 512;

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

/// A sound's number in the list, and whether it was there.
#[derive(Clone, Copy, Debug)]
enum Found {
    Listed(usize),
    /// It was added just now, and the clients are still to be told its name.
    Late(usize),
}

impl Sent {
    /// Whether the message of `game` itself has room for the sound (FTEBI-26.4).
    fn fits(&self, game: Game) -> bool {
        let entity = i32::try_from(self.entity).unwrap_or(i32::MAX);
        let (most, parts) = match game {
            Game::Quake => return true,
            Game::Hexen2 if self.number >= HEXEN2_MOST_SOUNDS => return false,
            Game::Hexen2 => (HEXEN2_ENTITY, SND_LARGESOUND),
            Game::QuakeWorld => (QUAKEWORLD_ENTITY, 0),
        };
        self.channel < LARGE_CHANNEL
            && entity < most
            && self.mask() & !(SND_VOLUME | SND_ATTENUATION | parts) == 0
    }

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
        let mask = (self.playing.flags & SOUND_TOLD) << SND_FLAGS_SHIFT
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

    /// Hexen II's message of a sound (H2-13.16).
    fn write_hexen2(&self, message: &mut Message) {
        let (number, more) = match self.number.checked_sub(HEXEN2_SOUNDS) {
            Some(over) => (over, hexen2::SND_OVERFLOW),
            None => (self.number, 0),
        };
        message.write_byte(SVC_SOUND);
        message.write_byte(self.mask() & (SND_VOLUME | SND_ATTENUATION) | more);
        message.write_bytes(&self.loudness());
        message.write_short(self.packed());
        message.write_byte(i32::try_from(number).unwrap_or(0));
        message.write_place(self.place);
    }

    /// QuakeWorld's own message of a sound.
    fn write_quake_world(&self, message: &mut Message) {
        let mask = self.mask();
        let mut packed = self.packed();
        if mask & SND_VOLUME != 0 {
            packed |= quakeworld::SND_VOLUME;
        }
        if mask & SND_ATTENUATION != 0 {
            packed |= quakeworld::SND_ATTENUATION;
        }
        message.write_byte(SVC_SOUND);
        message.write_short(packed);
        message.write_bytes(&self.loudness());
        message.write_byte(i32::try_from(self.number).unwrap_or(0));
        message.write_place(self.place);
    }

    /// The parts of a message that can say everything of a sound, after its number.
    fn write_extended(&self, message: &mut Message) {
        let mask = self.mask();
        let number = i32::try_from(self.number).unwrap_or(0);
        message.write_byte(mask);
        if mask & SND_MOREFLAGS != 0 {
            message.write_uint64(u64::from((mask >> SND_FLAGS_SHIFT).cast_unsigned()));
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

impl ServerCall<'_, '_, '_> {
    /// The message of a sound (FTEBI-26.4).
    fn sound_message(&self, sound: &Sent) -> Vec<u8> {
        let fits = sound.fits(self.game());
        self.message_of(|message| match self.game() {
            Game::Quake => {
                message.write_byte(SVC_SOUND);
                sound.write_extended(message);
            }
            Game::Hexen2 if fits => sound.write_hexen2(message),
            Game::QuakeWorld if fits => sound.write_quake_world(message),
            Game::Hexen2 | Game::QuakeWorld => {
                message.write_byte(i32::from(SVC_SOUND_EXTENDED));
                sound.write_extended(message);
            }
        })
    }

    /// `SVQ1_StartSound` with no place of its own (FTEBI-26.2).
    fn sound_of_entity(&mut self, mut start: Start<'_>) -> Result<(), RunError> {
        let n = start.entity;
        let place = match (self.solid(n), self.game()) {
            (Solid::Bsp | Solid::BspTrigger, _) => {
                start.playing.flags |= SOUND_RELIABLE;
                self.centre(n)
            }
            (_, Game::QuakeWorld) => self.vector(n, "origin"),
            (_, Game::Quake | Game::Hexen2) => self.centre(n),
        };
        let velocity = if start.playing.flags & SOUND_SENDS_VELOCITY == 0 {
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
        let found = match start.sample {
            None => Found::Listed(0),
            Some(b"") => return Ok(()),
            Some(sample) => match self.found_sound(sample)? {
                Some(found) => found,
                None => return Ok(()),
            },
        };
        let (number, is_late) = match found {
            Found::Listed(number) => (number, false),
            Found::Late(number) => (number, true),
        };
        let is_reliable = is_late || start.playing.flags & SOUND_RELIABLE != 0;
        let reach = if start.playing.flags & SOUND_FOR_ONE != 0 {
            Reach::One(Followers::Too)
        } else if is_reliable || !self.is_on("sv_phs") || start.attenuation == 0.0 {
            Reach::All
        } else {
            Reach::Heard(place, Ears::Origin)
        };
        let message = self.sound_message(&Sent {
            entity: start.entity,
            channel: start.channel,
            number,
            volume: start.volume,
            attenuation: start.attenuation,
            place,
            velocity,
            playing: start.playing,
        });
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
            let wish = self.info_text(InfoTable::User(id.info_slot()), b"rsnd");
            let delivery = if is_reliable || wish.is_empty() {
                audience.delivery
            } else if atoi(&wish) == 0 {
                Delivery::Datagram
            } else {
                Delivery::Reliable
            };
            // One that waits for the name of the sound is told it first.
            self.tell_now(id, &Subject::Sound(number))?;
            self.send(id, delivery, &message)?;
        }
        Ok(())
    }

    /// The number of the sound `sample`, which is added to the list when it is not there
    /// (FTEBI-23.1); `None` when the list is full.
    fn found_sound(&mut self, sample: &[u8]) -> Result<Option<Found>, RunError> {
        let name = String::from_utf8_lossy(sample).into_owned();
        let engine = self.server.builtins.engine_mut();
        let number = engine.precache_index(Precache::Sound, &name);
        if let Some(number) = number.filter(|number| *number > 0) {
            return Ok(Some(Found::Listed(number)));
        }
        if engine.precache(Precache::Sound, &name).is_err() {
            let told = format!("SV_StartSound: {name} not precached\n");
            self.con_dprintf(told.as_bytes())?;
            return Ok(None);
        }
        let told = format!("WARNING: SV_StartSound: sound {name} not precached\n");
        self.con_printf(told.as_bytes())?;
        let number = self.tell_of_name(Precache::Sound, &name)?;
        Ok(Some(Found::Late(number)))
    }

    /// A sound that the engine starts.
    pub(in crate::messages) fn start_sound_fte(
        &mut self,
        sound: &SoundStart,
    ) -> Result<(), RunError> {
        self.sound_of_entity(Start {
            entity: sound.entity.index(),
            channel: sound.channel,
            sample: Some(&sound.sample),
            volume: sound.volume,
            attenuation: sound.attenuation,
            playing: Playing::default(),
        })
    }

    /// Answers `function` when it is one that starts a sound or stops one.
    pub(super) fn sound_builtin(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::Sound => self.sound_fte(),
            Function::Pointsound => self.pointsound(),
            Function::StopSound => self.stopsound(),
            Function::LocalsoundQex => self.localsound(),
            Function::Ambientsound => self.ambientsound(),
            _ => return None,
        })
    }

    /// Parameter `n`, which a call may leave out.
    pub(crate) fn parm_given(&self, n: u16) -> Option<f32> {
        (self.argc() > usize::from(n)).then(|| self.vm.parm_float(n))
    }

    /// `PF_sound` (FTEBI-26.5).
    fn sound_fte(&mut self) -> Result<(), RunError> {
        let entity = self.vm.parm_edict(PARM0)?;
        let mut channel = float_to_int(self.vm.parm_float(PARM1));
        let sample = self.parm_text(PARM2);
        let volume = float_to_int(self.vm.parm_float(PARM3) * VOLUME_SCALE);
        let flags = match (self.parm_given(PARM6), self.game()) {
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
                    SOUND_RELIABLE
                }
            }
            (None, Game::Quake | Game::Hexen2) => 0,
        };
        if volume < 0 {
            return Ok(());
        }
        self.sound_of_entity(Start {
            entity,
            channel,
            sample: Some(&sample),
            volume: volume.min(DEFAULT_SOUND_PACKET_VOLUME),
            attenuation: self.vm.parm_float(PARM4),
            playing: Playing {
                flags,
                rate: self.parm_given(PARM5).map_or(0.0, |pitch| pitch * PERCENT),
                offset: self.parm_given(PARM7).map_or(0, float_to_int),
            },
        })
    }

    /// `PF_pointsound`: a sound at a place, of the world (FTEBI-26.6).
    fn pointsound(&mut self) -> Result<(), RunError> {
        let place = Vec3::from(self.vm.parm_vector(PARM0));
        let sample = self.parm_text(PARM1);
        let volume = (self.vm.parm_float(PARM2) * VOLUME_SCALE).min(BYTE);
        let start = Start {
            entity: 0,
            channel: 0,
            sample: Some(&sample),
            volume: float_to_int(volume),
            attenuation: self.vm.parm_float(PARM3),
            playing: Playing {
                rate: self.parm_given(PARM4).map_or(0.0, |pitch| pitch * PERCENT),
                ..Playing::default()
            },
        };
        self.sound_at(&start, place, Vec3::ZERO)
    }

    /// `PF_StopSound`: the sound with no number ends what an entity plays on a channel
    /// (FTEBI-26.6).
    fn stopsound(&mut self) -> Result<(), RunError> {
        let start = Start {
            entity: self.vm.parm_edict(PARM0)?,
            channel: float_to_int(self.vm.parm_float(PARM1)),
            sample: None,
            volume: 1,
            attenuation: 0.0,
            playing: Playing {
                flags: SOUND_RELIABLE,
                ..Playing::default()
            },
        };
        self.sound_of_entity(start)
    }

    /// `PF_localsound_qex` (FTEBI-26.7).
    fn localsound(&mut self) -> Result<(), RunError> {
        let entity = self.vm.parm_edict(PARM0)?;
        let sample = self.parm_text(PARM1);
        let Some(id) = self.client_of(entity) else {
            return self.con_printf(b"tried to localsound to a non-client\n");
        };
        if !self.is_playing(id) {
            return Ok(());
        }
        let start = Start {
            entity,
            channel: 0,
            sample: Some(&sample),
            volume: DEFAULT_SOUND_PACKET_VOLUME,
            attenuation: 0.0,
            playing: Playing {
                flags: SOUND_FOR_ONE | SOUND_RELIABLE | SOUND_DRY | SOUND_CENTRED,
                rate: 1.0,
                offset: 0,
            },
        };
        let place = self.vector(entity, "origin");
        self.with_message_entity(entity, |call| call.sound_at(&start, place, Vec3::ZERO))
    }

    /// `PF_ambientsound` (FTEBI-26.8).
    fn ambientsound(&mut self) -> Result<(), RunError> {
        let place = Vec3::from(self.vm.parm_vector(PARM0));
        let sample = self.parm_text(PARM1);
        let volume = float_to_int(self.vm.parm_float(PARM2) * VOLUME_SCALE)
            .clamp(0, DEFAULT_SOUND_PACKET_VOLUME);
        let attenuation = self.vm.parm_float(PARM3) * ATTENUATION_SCALE;
        let attenuation = float_to_int(attenuation.clamp(0.0, BYTE));
        let name = String::from_utf8_lossy(&sample).into_owned();
        let engine = self.server.builtins.engine();
        let number = engine.precache_index(Precache::Sound, &name);
        let Some(number) = number.filter(|number| *number > 0) else {
            return self.con_printf(&[b"no precache: ", sample.as_slice(), b"\n"].concat());
        };
        let short = i32::try_from(number).unwrap_or(0);
        let is_far = number > usize::from(u8::MAX);
        let game = self.game();
        match game {
            Game::Quake if is_far && self.server.messages.protocol.is_netquake() => return Ok(()),
            Game::Quake | Game::QuakeWorld | Game::Hexen2 => {}
        }
        let message = self.message_of(|message| {
            match (game, is_far) {
                (Game::Quake, true) => message.write_byte(SVC_SPAWNSTATICSOUND2),
                (Game::QuakeWorld, true) => message.write_bytes(&[SVC_STATIC_SOUND_EXTENDED, 1]),
                (Game::Hexen2, _) | (_, false) => message.write_byte(SVC_SPAWNSTATICSOUND),
            }
            message.write_place(place);
            match (game, is_far) {
                (Game::Hexen2, _) | (Game::Quake, true) => message.write_short(short),
                (Game::QuakeWorld, true) => message.write_uleb128(number),
                (Game::Quake | Game::QuakeWorld, false) => message.write_byte(short),
            }
            message.write_byte(volume);
            message.write_byte(attenuation);
        });
        self.share(MessageDest::Init, &message)
    }
}

#[cfg(test)]
mod tests {
    use qc_progs::Game;
    use qs_units::Vec3;

    use super::{Playing, Sent};

    const SENT: Sent = Sent {
        entity: 1,
        channel: 1,
        number: 1,
        volume: 255,
        attenuation: 1.0,
        place: Vec3::ZERO,
        velocity: Vec3::ZERO,
        playing: Playing {
            flags: 0,
            rate: 1.0,
            offset: 0,
        },
    };

    // spec FTEBI-26.4: what QuakeWorld's and Hexen II's own messages have room for
    #[test]
    fn a_game_s_own_message_has_so_much_room() {
        let fits = |sent: Sent| [Game::QuakeWorld, Game::Hexen2].map(|game| sent.fits(game));
        for (sent, room) in [
            (SENT, [true, true]),
            (
                Sent {
                    volume: 9,
                    attenuation: 2.0,
                    ..SENT
                },
                [true, true],
            ),
            (Sent { channel: 7, ..SENT }, [true, true]),
            (Sent { channel: 8, ..SENT }, [false, false]),
            (
                Sent {
                    entity: 2047,
                    ..SENT
                },
                [true, true],
            ),
            (
                Sent {
                    entity: 2048,
                    ..SENT
                },
                [false, true],
            ),
            (
                Sent {
                    entity: 4095,
                    ..SENT
                },
                [false, true],
            ),
            (
                Sent {
                    entity: 4096,
                    ..SENT
                },
                [false, false],
            ),
            (
                Sent {
                    number: 255,
                    ..SENT
                },
                [true, true],
            ),
            (
                Sent {
                    number: 256,
                    ..SENT
                },
                [false, true],
            ),
            (
                Sent {
                    number: 511,
                    ..SENT
                },
                [false, true],
            ),
            (
                Sent {
                    number: 512,
                    ..SENT
                },
                [false, false],
            ),
            (
                Sent {
                    velocity: Vec3::new(1.0, 0.0, 0.0),
                    ..SENT
                },
                [false, false],
            ),
        ] {
            assert_eq!(fits(sent), room, "{sent:?}");
        }
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_csqc.c, PF_cs_sound, PF_cs_pointsound, PF_soundupdate, PF_stopsound, PF_getsoundtime, PF_getchannellevel, PF_cl_ambientsound, PF_cs_setlistener, PF_cs_setupreverb
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_clcmd.c, PF_soundlength, PF_cl_localsound, PF_cl_queueaudio, PF_cl_getqueuedaudiotime
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/snd_dma.c, S_UpdateSound, S_GetSoundTime, S_LocalSound2

//! The sounds that a client's program plays (CSM-14).

use qc_builtins::Span;
use qc_builtins::fte::Function;
use qc_edict::EdictNumber;
use qc_vm::RunError;
use qc_vm::convert::float_to_int;
use qs_units::Vec3;

use super::effects::Effect;
use crate::HALF;
use crate::builtins::{PARM3, PARM4, PARM5, PARM6, PARM7};
use crate::fteqw::map::MapCall;
use crate::fteqw::spawning::SOLID_BSP;
use crate::server::ServerCall;

/// A pitch is in percent.
const PERCENT: f32 = 0.01;

/// `CF_NOSPACIALISE`, `CF_NOREVERB` and `CF_CLI_INACTIVE`: a sound in the player's head, which
/// also plays while the window is not in front.
const LOCAL: i32 = 4 | 32 | 2048;

/// A sound that a client's program starts, or changes.
#[derive(Clone, Debug, PartialEq)]
pub struct ClientSound {
    /// The program's own entity that makes it, which is none of the server's.
    pub entity: EdictNumber,
    pub channel: i32,
    pub name: Vec<u8>,
    /// Where it is, `None` when it is where the listener is. A volume below 0 stops the sound.
    pub place: Option<Vec3>,
    pub velocity: Vec3,
    pub volume: f32,
    pub attenuation: f32,
    /// How fast it plays, 1 as it was recorded and 0 for the same.
    pub rate: f32,
    /// `CF_*`: how it is played.
    pub flags: i32,
    /// How many seconds in it starts.
    pub offset: f32,
}

/// Samples of the program's own making, played after those that it queued before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueuedAudio {
    /// How many samples of each channel are for one second.
    pub rate: u32,
    /// 1, or 2 whose samples take turns.
    pub channels: u16,
    pub samples: Vec<i16>,
}

/// How a program's samples are in its memory.
#[derive(Clone, Copy)]
enum Width {
    UnsignedByte,
    SignedByte,
    Short,
}

impl Width {
    /// The one that the program calls `number`.
    const fn of(number: i32) -> Option<Self> {
        match number {
            8 => Some(Self::UnsignedByte),
            -8 => Some(Self::SignedByte),
            -16 => Some(Self::Short),
            _ => None,
        }
    }

    const fn bytes(self) -> usize {
        match self {
            Self::UnsignedByte | Self::SignedByte => 1,
            Self::Short => 2,
        }
    }

    fn read(self, bytes: &[u8]) -> Vec<i16> {
        /// The byte that is silence, of those without a sign.
        const SILENCE: u8 = 128;
        let widened = |byte: u8| i16::from_le_bytes([0, byte]);
        match self {
            Self::UnsignedByte => {
                let signed = |byte: &u8| widened(byte.wrapping_sub(SILENCE));
                bytes.iter().map(signed).collect()
            }
            Self::SignedByte => bytes.iter().map(|byte| widened(*byte)).collect(),
            Self::Short => {
                let (pairs, _) = bytes.as_chunks();
                pairs.iter().map(|pair| i16::from_le_bytes(*pair)).collect()
            }
        }
    }
}

/// `playerview_t.audio`: where a player hears from until the next frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Listener {
    pub seat: usize,
    /// The entity whose own sounds are in the player's head.
    pub entity: EdictNumber,
    pub origin: Vec3,
    pub velocity: Vec3,
    pub forward: Vec3,
    pub right: Vec3,
    pub up: Vec3,
    /// The number of the echo.
    pub reverb: i32,
}

/// How an echo sounds: OpenAL's `EAXREVERBPROPERTIES`, as the program has it in its memory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reverb {
    pub number: i32,
    pub properties: Vec<u8>,
}

impl MapCall<'_, '_, '_> {
    /// Answers `function` when it is one about sounds; `None` when it is another's.
    pub(super) fn client_sounds(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::CsSound => self.play(),
            Function::CsSetlistener => self.setlistener(),
            Function::CsSetupreverb => self.setup_reverb(),
            Function::CsPointsound => self.play_at(),
            Function::Soundupdate => self.change_sound(),
            Function::Stopsound => self.silence(),
            Function::Getsoundtime => self.getsoundtime(),
            Function::Getchannellevel => self.getchannellevel(),
            Function::Soundlength => self.soundlength(),
            Function::ClAmbientsound => self.play_always(),
            Function::ClLocalsound => self.play_locally(),
            Function::ClQueueaudio => self.queueaudio(),
            Function::ClGetqueuedaudiotime => {
                let seconds = self.world().side().devices.get().queued_audio();
                self.give(seconds)
            }
            _ => return None,
        })
    }

    /// The sound that the parameters of `sound` and `soundupdate` describe.
    fn sound_of_entity(&mut self) -> Result<ClientSound, RunError> {
        let entity = self.entity(0)?;
        let channel = self.int_of(1)?;
        let name = self.text(2)?;
        let volume = self.number_of(PARM3)?;
        let attenuation = self.number_of(PARM4)?;
        let pitch = self.optional(PARM5)?.unwrap_or(0.0);
        let flags = if self.call().argc() > PARM6 {
            self.int_of(PARM6)?
        } else {
            0
        };
        let offset = self.optional(PARM7)?.unwrap_or(0.0);
        let world = self.world();
        let mut place = world.vector(entity, "origin");
        #[expect(
            clippy::float_cmp_const,
            reason = "spec CSM-14.1: FTEQW compares the field as it is"
        )]
        let is_brush = world.float(entity, "solid") == SOLID_BSP;
        if is_brush {
            place += world.vector(entity, "mins") * HALF;
            place += world.vector(entity, "maxs") * HALF;
        }
        Ok(ClientSound {
            entity: EdictNumber::new(entity),
            channel,
            name,
            place: Some(place),
            velocity: world.vector(entity, "velocity"),
            volume,
            attenuation,
            rate: pitch * PERCENT,
            flags,
            offset,
        })
    }

    /// `PF_cs_setlistener` (CSM-14.6).
    fn setlistener(&mut self) -> Result<(), RunError> {
        let origin = self.point(0)?;
        let [forward, right, up] = [self.point(1)?, self.point(2)?, self.point(PARM3)?];
        let reverb = self.optional(PARM4)?.map_or(0, float_to_int);
        let velocity = if self.call().argc() > PARM5 {
            self.point(PARM5)?
        } else {
            Vec3::ZERO
        };
        let mut world = self.world();
        let own = world.named_global("player_localentnum");
        let side = world.side();
        let seen = side.player().map_or(0, |seat| seat.view_entity);
        let entity = own.map_or(seen, |own| float_to_int(own.as_f32()));
        let listener = Listener {
            seat: side.seat.unwrap_or(0),
            entity: EdictNumber::new(usize::try_from(entity).unwrap_or(0)),
            origin,
            velocity,
            forward,
            right,
            up,
            reverb,
        };
        world.show_effect(Effect::Listener(listener));
        Ok(())
    }

    /// `PF_cs_setupreverb` (CSM-14.7).
    fn setup_reverb(&mut self) -> Result<(), RunError> {
        let number = self.int_of(0)?;
        let (address, size) = (self.whole(1)?, self.whole(2)?);
        let mut world = self.world();
        let properties = u32::try_from(address).ok().and_then(|address| {
            let size = usize::try_from(size).ok()?;
            world.vm.machine_view().read_memory(address, size)
        });
        let Some(properties) = properties else {
            return self.refuse("PF_cs_setupreverb: invalid reverb pointer\n");
        };
        world.show_effect(Effect::Reverb(Reverb { number, properties }));
        Ok(())
    }

    fn play(&mut self) -> Result<(), RunError> {
        let sound = self.sound_of_entity()?;
        self.world().play_sound(sound);
        Ok(())
    }

    fn play_at(&mut self) -> Result<(), RunError> {
        let sound = ClientSound {
            volume: self.number_of(2)?,
            attenuation: self.number_of(PARM3)?,
            rate: self.optional(PARM4)?.unwrap_or(0.0) * PERCENT,
            ..ClientSound::at(self.point(0)?, &self.text(1)?)
        };
        self.world().play_sound(sound);
        Ok(())
    }

    /// `PF_soundupdate` (CSM-14.3).
    fn change_sound(&mut self) -> Result<(), RunError> {
        let sound = self.sound_of_entity()?;
        let mut world = self.world();
        let plays = world.sound_time(sound.entity, sound.channel).is_some();
        if plays {
            world.show_effect(Effect::ChangeSound(sound));
        } else {
            world.play_sound(sound);
        }
        self.give(if plays { 1.0 } else { 0.0 })
    }

    fn silence(&mut self) -> Result<(), RunError> {
        let entity = EdictNumber::new(self.entity(0)?);
        let channel = self.int_of(1)?;
        self.world()
            .show_effect(Effect::StopSound { entity, channel });
        Ok(())
    }

    fn getsoundtime(&mut self) -> Result<(), RunError> {
        let entity = EdictNumber::new(self.entity(0)?);
        let channel = self.int_of(1)?;
        let time = self.world().sound_time(entity, channel);
        self.give(time.unwrap_or(-1.0))
    }

    fn getchannellevel(&mut self) -> Result<(), RunError> {
        let entity = EdictNumber::new(self.entity(0)?);
        let channel = self.int_of(1)?;
        let level = {
            let mut world = self.world();
            world.side().devices.get().sound_level(entity, channel)
        };
        self.give(level.unwrap_or(-1.0))
    }

    fn soundlength(&mut self) -> Result<(), RunError> {
        let name = self.text(0)?;
        let seconds = self.world().side().devices.get().sound_length(&name);
        self.give(seconds)
    }

    /// `PF_cl_ambientsound`: a sound that never ends.
    fn play_always(&mut self) -> Result<(), RunError> {
        let sound = Effect::StaticSound {
            place: self.point(0)?,
            name: self.text(1)?,
            volume: self.number_of(2)?,
            attenuation: self.number_of(PARM3)?,
        };
        self.world().show_effect(sound);
        Ok(())
    }

    /// `PF_cl_localsound` (CSM-14.4).
    fn play_locally(&mut self) -> Result<(), RunError> {
        let name = self.text(0)?;
        let channel = if self.call().argc() > 1 {
            self.int_of(1)?
        } else {
            0
        };
        let sound = ClientSound {
            channel,
            volume: self.optional(2)?.unwrap_or(1.0),
            place: None,
            attenuation: 0.0,
            flags: LOCAL,
            ..ClientSound::at(Vec3::ZERO, &name)
        };
        self.world().play_sound(sound);
        Ok(())
    }

    /// `PF_cl_queueaudio` (CSM-14.5).
    fn queueaudio(&mut self) -> Result<(), RunError> {
        const BAD: f32 = -1.0;
        const UNSUPPORTED: f32 = -2.0;
        let rate = u32::try_from(self.whole(0)?).unwrap_or(0);
        let channels = u16::try_from(self.whole(1)?).unwrap_or(0);
        let width = self.whole(2)?;
        let pointer = self.whole(PARM3)?;
        let frames = usize::try_from(self.whole(PARM4)?).unwrap_or(0);
        if rate == 0 || !(1..=2).contains(&channels) || frames == 0 {
            return self.give(BAD);
        }
        let Some(width) = Width::of(width) else {
            return self.give(UNSUPPORTED);
        };
        let size = frames
            .checked_mul(usize::from(channels))
            .and_then(|samples| samples.checked_mul(width.bytes()));
        let bytes = size.and_then(|size| {
            self.call().read_span(Span {
                pointer,
                offset: 0,
                size,
            })
        });
        let Some(bytes) = bytes else {
            return self.give(BAD);
        };
        self.world().show_effect(Effect::Audio(QueuedAudio {
            rate,
            channels,
            samples: width.read(&bytes),
        }));
        self.give(1.0)
    }
}

impl ClientSound {
    /// The sound `name` at `place`, as loud as it was recorded, of no entity's.
    pub(in crate::fteqw) fn at(place: Vec3, name: &[u8]) -> Self {
        Self {
            entity: EdictNumber::WORLD,
            channel: 0,
            name: name.to_vec(),
            place: Some(place),
            velocity: Vec3::ZERO,
            volume: 1.0,
            attenuation: 1.0,
            rate: 0.0,
            flags: 0,
            offset: 0.0,
        }
    }

    fn is_on(&self, entity: EdictNumber, channel: i32) -> bool {
        self.entity == entity && self.channel == channel
    }
}

impl ServerCall<'_, '_, '_> {
    /// `S_StartSound`: a sound without a name is none.
    pub(super) fn play_sound(&mut self, sound: ClientSound) {
        if !sound.name.is_empty() {
            self.show_effect(Effect::Sound(sound));
        }
    }

    /// `S_GetSoundTime`: how far the sound on `channel` of `entity` is. A sound that the client has
    /// yet to start is at its start (CSM-14.3).
    fn sound_time(&mut self, entity: EdictNumber, channel: i32) -> Option<f32> {
        let side = self.side();
        for effect in side.asked.effects.iter().rev() {
            match effect {
                Effect::Sound(sound) if sound.is_on(entity, channel) => {
                    return (sound.volume >= 0.0).then_some(sound.offset);
                }
                Effect::ChangeSound(sound)
                    if sound.is_on(entity, channel) && sound.volume < 0.0 =>
                {
                    return None;
                }
                Effect::StopSound {
                    entity: stopped,
                    channel: on,
                } if *stopped == entity && *on == channel => return None,
                _ => {}
            }
        }
        side.devices.get().sound_time(entity, channel)
    }
}

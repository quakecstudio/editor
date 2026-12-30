// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/snd_dma.c, S_StartSound, S_UpdateSoundCard, SND_PickChannel, SND_Spatialize, S_StopSoundCard, S_StaticSound, S_UpdateCard, S_LocalSound2, S_GetSoundTime, S_GetChannelLevel, S_RawAudio, S_RawAudioQueued
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/snd_mix.c, S_PaintChannels, SND_PaintChannel8_O2I1, SND_PaintChannel8_O2I2, SND_PaintChannel16_O2I1, SND_PaintChannel16_O2I2

//! FTEQW's channels (SND-7): as many as there are sounds, each with a rate, a place that may
//! follow its entity, and flags.

use std::collections::VecDeque;

use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qs_units::Vec3;
use qs_wav::{Channels, Recording, Samples};

use crate::SoundEntity;
use crate::mixer::{Listener, Random, SND_NOMINAL_CLIP_DIST, SND_NUM_AMBIENTS, Start, Volumes};
use crate::sfx::{Resampling, SamplePos, SfxId, SoundData, SoundTable};

/// The bits after the point of a place in a sound, `PITCHSHIFT`.
const PITCH_BITS: u32 = 6;
/// A rate of one, `1 << PITCH_BITS`.
const NORMAL_RATE: i32 = 1 << PITCH_BITS;
/// The bits of a place that are after the point.
const PITCH_FRACTION: i64 = (1 << PITCH_BITS) - 1;
/// The fraction bits of a volume.
const VOLUME_BITS: u32 = 8;
/// The loudest volume.
const LOUDEST: i32 = 255;
/// [`LOUDEST`] as the float that a volume is scaled by.
const VOLUME_SCALE: f32 = 255.0;
/// The part of a second by which one of two identical sounds is late.
const LATEST: f32 = 0.1;
/// The speed of sound, in units per second.
const SPEED_OF_SOUND: f32 = 9000.0;
/// What rounds a number to the nearest whole one.
const HALF: f32 = 0.5;
/// The channel of the client's own sounds.
const LOCAL_CHANNEL: i32 = 256;
/// The seconds of a program's samples that wait at most.
const LONGEST_QUEUE: u32 = 2;

/// How a sound plays, FTE's `CF_` flags.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SoundFlags(u32);

impl SoundFlags {
    /// It starts again at its end.
    pub const LOOPED: Self = Self(2);
    /// It is as loud in both ears, and still fades with its distance.
    pub const BOTH_EARS: Self = Self(4);
    /// The `volume` setting does not matter to it.
    pub const OWN_VOLUME: Self = Self(16);
    /// It moves with its entity.
    pub const FOLLOWS: Self = Self(64);
    /// It does not start while another one plays on its channel.
    pub const KEEPS_OTHERS: Self = Self(128);

    /// The flags of the number `bits`.
    #[must_use]
    pub const fn new(bits: u32) -> Self {
        Self(bits)
    }

    /// These flags and `more`.
    #[must_use]
    pub const fn with(self, more: Self) -> Self {
        Self(self.0 | more.0)
    }

    /// Whether these flags have all of `flags`.
    #[must_use]
    pub const fn has(self, flags: Self) -> bool {
        self.0 & flags.0 == flags.0
    }
}

/// What FTEQW is told of a sound beside what id's engine is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Playing {
    /// How fast the thing that makes the sound moves.
    pub velocity: Vec3,
    /// How fast the sound plays; 0 is as it was recorded.
    pub rate: f32,
    /// The seconds into the sound that it starts at. Below 0, it starts that much later.
    pub offset: f32,
    /// How it plays.
    pub flags: SoundFlags,
}

impl Default for Playing {
    fn default() -> Self {
        Self {
            velocity: Vec3::ZERO,
            rate: 1.0,
            offset: 0.0,
            flags: SoundFlags::default(),
        }
    }
}

/// FTEQW's settings of the sound.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FteqwSoundSettings {
    /// `mastervolume`.
    pub master_volume: f32,
    /// `s_localvolume`: how loud the player's own sounds are.
    pub own_volume: f32,
    /// `s_nominaldistance`: where a sound of attenuation 1 falls silent.
    pub nominal_distance: f32,
    /// `s_doppler`: how much a speed changes the rate.
    pub doppler: f32,
    /// `s_doppler_min` and `s_doppler_max`.
    pub doppler_limits: (f32, f32),
    /// `snd_playbackrate` times the game's speed.
    pub rate: f32,
}

impl Default for FteqwSoundSettings {
    fn default() -> Self {
        Self {
            master_volume: 1.0,
            own_volume: 1.0,
            nominal_distance: SND_NOMINAL_CLIP_DIST,
            doppler: 0.0,
            doppler_limits: (HALF, 2.0),
            rate: 1.0,
        }
    }
}

/// Whether a channel was made for a sound that the map plays all the time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Lasting {
    #[default]
    Once,
    Static,
}

/// One of FTEQW's channels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Voice {
    sfx: Option<SfxId>,
    volumes: Volumes,
    /// The place in the sound, with [`PITCH_BITS`] after the point. Below 0, it has not started.
    pos: i64,
    rate: i32,
    flags: SoundFlags,
    lasting: Lasting,
    entity: SoundEntity,
    channel: i32,
    origin: Vec3,
    velocity: Vec3,
    dist_mult: f32,
    master_vol: i32,
}

/// Who hears, and what they set.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Hearing<'h> {
    pub(crate) listener: &'h Listener,
    pub(crate) view_entity: SoundEntity,
    pub(crate) volume: f32,
}

/// FTEQW's channels.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Voices {
    voices: Vec<Voice>,
    ambient: [Voice; SND_NUM_AMBIENTS],
    /// The samples that a program made, at the mixer's rate.
    queued: VecDeque<(i16, i16)>,
    speed: u32,
    pub(crate) settings: FteqwSoundSettings,
}

/// A float as C's `int`, held inside 0 to 255.
fn volume(value: f32) -> i32 {
    float_to_int(value).clamp(0, LOUDEST)
}

/// The whole moment that the place `pos` is in.
fn moment(pos: i64) -> usize {
    usize::try_from(pos >> PITCH_BITS).unwrap_or(0)
}

/// `count` moments as a place.
fn place(count: usize) -> i64 {
    i64::try_from(count)
        .unwrap_or(i64::MAX)
        .saturating_mul(i64::from(NORMAL_RATE))
}

impl Voice {
    /// `SND_Spatialize`: how loud the sound is in each ear.
    fn spatialize(&mut self, hearing: Hearing<'_>, settings: &FteqwSoundSettings) {
        let setting = if self.flags.has(SoundFlags::OWN_VOLUME) {
            settings.master_volume
        } else {
            hearing.volume
        };
        let loudness = int_to_float(self.master_vol);
        let both = |value: f32| {
            let value = volume(value);
            Volumes {
                left: value,
                right: value,
            }
        };
        if self.entity == hearing.view_entity && self.entity != SoundEntity::default() {
            self.volumes = both(loudness * settings.own_volume * setting);
            return;
        }
        let (direction, length) = (self.origin - hearing.listener.origin).normalize();
        let near = double_to_float(1.0 - f64::from(length * self.dist_mult));
        if self.flags.has(SoundFlags::BOTH_EARS) || self.dist_mult == 0.0 {
            self.volumes = both(loudness * near * setting);
            return;
        }
        if settings.doppler != 0.0 {
            let speed = hearing.listener.velocity + self.velocity;
            let (least, most) = settings.doppler_limits;
            let scale = (1.0 + settings.doppler * direction.dot(speed) / SPEED_OF_SOUND)
                .min(most)
                .max(least);
            self.rate = float_to_int(int_to_float(NORMAL_RATE) * scale + HALF).max(1);
        }
        let side = hearing.listener.right.dot(direction);
        self.volumes = Volumes {
            left: volume(loudness * (near * (1.0 - side)) * setting),
            right: volume(loudness * (near * (1.0 + side)) * setting),
        };
    }

    /// The voice's sound over the next moments, added to `buffer`.
    fn paint(&mut self, data: &SoundData, buffer: &mut [(i32, i32)]) {
        let end = place(data.length());
        let rate = i64::from(self.rate.max(1));
        let restart = match data.loopstart() {
            Some(start) => Some(place(start)),
            None if self.flags.has(SoundFlags::LOOPED) => Some(0),
            None => None,
        };
        if self.volumes == Volumes::SILENT {
            let step = i64::try_from(buffer.len())
                .unwrap_or(i64::MAX)
                .saturating_mul(rate);
            self.pos = self.pos.saturating_add(step);
            if self.pos > end {
                match restart {
                    Some(start) => self.pos = start,
                    None => self.sfx = None,
                }
            }
            return;
        }
        for pair in buffer {
            if self.pos >= end {
                let Some(start) = restart else {
                    self.sfx = None;
                    return;
                };
                self.pos = start | (self.pos & PITCH_FRACTION);
                if self.pos >= end {
                    return;
                }
            }
            if self.pos >= 0 {
                let (left, right) = self.sample(data);
                pair.0 = pair.0.saturating_add(left);
                pair.1 = pair.1.saturating_add(right);
                self.pos = self.pos.saturating_add(rate);
            } else {
                // A late sound starts at its first sample.
                self.pos = self.pos.saturating_add(rate).min(0);
            }
        }
    }

    /// What the voice adds to each ear now.
    fn sample(&self, data: &SoundData) -> (i32, i32) {
        let at = SamplePos::new(moment(self.pos));
        let fraction = self.pos & PITCH_FRACTION;
        let (mut left, mut right) = data.moment(at);
        let mut bits = VOLUME_BITS;
        if data.is_smoothed() {
            let (next, _) = data.moment(SamplePos::new(at.get().saturating_add(1)));
            let before = i64::from(NORMAL_RATE).saturating_sub(fraction);
            left = left
                .saturating_mul(before)
                .saturating_add(next.saturating_mul(fraction));
            right = left;
            bits = bits.saturating_add(PITCH_BITS);
        }
        let ear = |sample: i64, volume| {
            i32::try_from(sample.saturating_mul(i64::from(volume)) >> bits).unwrap_or_default()
        };
        (ear(left, self.volumes.left), ear(right, self.volumes.right))
    }

    /// Whether the voice plays a sound of `entity` on `channel`.
    fn plays(&self, entity: SoundEntity, channel: i32) -> bool {
        self.sfx.is_some() && self.entity == entity && self.channel == channel
    }
}

impl Voices {
    pub(crate) fn new(speed: u32) -> Self {
        Self {
            voices: Vec::new(),
            ambient: [Voice::default(); SND_NUM_AMBIENTS],
            queued: VecDeque::new(),
            speed,
            settings: FteqwSoundSettings::default(),
        }
    }

    pub(crate) fn stop_all(&mut self) {
        self.voices.clear();
        self.queued.clear();
        self.ambient = [Voice::default(); SND_NUM_AMBIENTS];
    }

    /// `SND_PickChannel`: the voice of `entity`'s `channel`, or a free one, or a new one.
    fn pick(&mut self, entity: SoundEntity, channel: i32) -> usize {
        let same = self
            .voices
            .iter()
            .position(|voice| channel != 0 && voice.entity == entity && voice.channel == channel);
        same.or_else(|| self.voices.iter().rposition(|voice| voice.sfx.is_none()))
            .unwrap_or_else(|| {
                self.voices.push(Voice::default());
                self.voices.len().saturating_sub(1)
            })
    }

    /// A moment's count of `seconds`.
    fn moments(&self, seconds: f32) -> f32 {
        seconds * int_to_float(i32::try_from(self.speed).unwrap_or(i32::MAX))
    }

    /// `S_StartSound`: the index of the voice that plays `start`, if one does.
    pub(crate) fn start(
        &mut self,
        table: &mut SoundTable,
        rand: &mut dyn Random,
        hearing: Hearing<'_>,
        start: Start,
    ) -> Option<usize> {
        if start.playing.flags.has(SoundFlags::KEEPS_OTHERS)
            && self
                .voices
                .iter()
                .any(|voice| voice.plays(start.entnum, start.entchannel))
        {
            return None;
        }
        let index = self.pick(start.entnum, start.entchannel);
        let mut voice = self.voice_of(table, hearing, start, 0)?;
        // One of two identical sounds that start together is a little late, or it would only
        // make the other one louder.
        let together =
            self.voices.iter().enumerate().any(|(other, playing)| {
                other != index && playing.sfx == voice.sfx && playing.pos == 0
            });
        if together {
            let latest = float_to_int(self.moments(LATEST));
            let late = rand.rand().checked_rem(latest).unwrap_or(0);
            voice.pos = voice
                .pos
                .saturating_sub(i64::from(late).saturating_mul(i64::from(voice.rate)));
        }
        *self.voices.get_mut(index)? = voice;
        Some(index)
    }

    /// `S_UpdateSoundCard`: the voice that plays `start` from the place `from`. `None`, with
    /// the channel's sound stopped, when it is not to play.
    fn voice_of(
        &mut self,
        table: &mut SoundTable,
        hearing: Hearing<'_>,
        start: Start,
        from: i64,
    ) -> Option<Voice> {
        table.load(start.sfx);
        if start.fvol < 0.0 || table.data(start.sfx).is_none() {
            for voice in &mut self.voices {
                if start.entchannel != 0 && voice.plays(start.entnum, start.entchannel) {
                    voice.sfx = None;
                }
            }
            return None;
        }
        let playing = start.playing;
        let mut rate = if playing.rate == 0.0 {
            1.0
        } else {
            playing.rate
        } * self.settings.rate;
        if rate <= 0.0 {
            rate = 1.0;
        }
        let rate = float_to_int(int_to_float(NORMAL_RATE) * rate).max(1);
        let offset = float_to_int(self.moments(playing.offset) * int_to_float(rate));
        let mut voice = Voice {
            sfx: Some(start.sfx),
            volumes: Volumes::SILENT,
            pos: from.saturating_add(i64::from(offset)),
            rate,
            flags: playing.flags,
            lasting: Lasting::Once,
            entity: start.entnum,
            channel: start.entchannel,
            origin: start.origin,
            velocity: playing.velocity,
            dist_mult: start.attenuation / self.settings.nominal_distance,
            master_vol: float_to_int(start.fvol * VOLUME_SCALE),
        };
        voice.spatialize(hearing, &self.settings);
        Some(voice)
    }

    /// `S_UpdateSound`: the sound on the channel becomes `start` and goes on from its place, or
    /// `start` starts when none plays there.
    pub(crate) fn change(
        &mut self,
        table: &mut SoundTable,
        rand: &mut dyn Random,
        hearing: Hearing<'_>,
        start: Start,
    ) {
        let playing = self
            .voices
            .iter()
            .position(|voice| voice.plays(start.entnum, start.entchannel));
        let Some(index) = playing else {
            self.start(table, rand, hearing, start);
            return;
        };
        let from = self.voices.get(index).map_or(0, |voice| voice.pos);
        let changed = self.voice_of(table, hearing, start, from);
        if let Some(voice) = self.voices.get_mut(index) {
            match changed {
                Some(changed) => *voice = changed,
                None => voice.sfx = None,
            }
        }
    }

    /// `S_LocalSound2`: a sound in the player's head.
    pub(crate) fn local(sfx: SfxId, listener: &Listener) -> Start {
        Start {
            entnum: SoundEntity::default(),
            entchannel: LOCAL_CHANNEL,
            sfx,
            origin: listener.origin,
            fvol: 1.0,
            attenuation: 0.0,
            playing: Playing {
                flags: SoundFlags::BOTH_EARS,
                ..Playing::default()
            },
        }
    }

    /// `S_StopSoundCard`: the sound of `entity` on `channel` stops, or all of them on channel 0.
    pub(crate) fn stop(&mut self, entity: SoundEntity, channel: i32) {
        for voice in &mut self.voices {
            if voice.entity == entity && (channel == 0 || voice.channel == channel) {
                voice.sfx = None;
                if channel != 0 {
                    return;
                }
            }
        }
    }

    pub(crate) fn move_to(&mut self, entity: SoundEntity, channel: i32, origin: Vec3) {
        if let Some(voice) = self
            .voices
            .iter_mut()
            .find(|voice| voice.plays(entity, channel))
        {
            voice.origin = origin;
        }
    }

    /// The sounds that move with their entities go to where `places` says these are.
    pub(crate) fn follow(&mut self, places: &dyn Fn(SoundEntity) -> Option<Vec3>) {
        for voice in &mut self.voices {
            if voice.sfx.is_some()
                && voice.flags.has(SoundFlags::FOLLOWS)
                && let Some(origin) = places(voice.entity)
            {
                voice.origin = origin;
            }
        }
    }

    /// `S_StaticSound`: a sound that the map plays all the time.
    pub(crate) fn add_static(
        &mut self,
        hearing: Hearing<'_>,
        (sfx, origin): (SfxId, Vec3),
        (loudness, attenuation): (f32, f32),
    ) -> usize {
        let mut voice = Voice {
            sfx: Some(sfx),
            rate: NORMAL_RATE,
            flags: SoundFlags::LOOPED,
            lasting: Lasting::Static,
            origin,
            dist_mult: attenuation / self.settings.nominal_distance,
            master_vol: float_to_int(loudness * VOLUME_SCALE),
            ..Voice::default()
        };
        voice.spatialize(hearing, &self.settings);
        self.voices.push(voice);
        self.voices.len().saturating_sub(1)
    }

    /// The sounds of the listener's surroundings, and how loud each is before `volume`.
    pub(crate) fn surround(
        &mut self,
        sounds: [(Option<SfxId>, i32); SND_NUM_AMBIENTS],
        hearing: Hearing<'_>,
    ) {
        for (voice, (sfx, loudness)) in self.ambient.iter_mut().zip(sounds) {
            let loudness = volume(int_to_float(loudness) * hearing.volume);
            voice.sfx = sfx;
            voice.rate = NORMAL_RATE;
            voice.flags = SoundFlags::LOOPED.with(SoundFlags::BOTH_EARS);
            voice.volumes = Volumes {
                left: loudness,
                right: loudness,
            };
        }
    }

    /// `S_UpdateCard`: every voice's volumes for this frame. A static sound is mixed with an
    /// earlier voice of the same sound.
    pub(crate) fn update(&mut self, hearing: Hearing<'_>) {
        for index in 0..self.voices.len() {
            let Some((before, rest)) = self.voices.split_at_mut_checked(index) else {
                return;
            };
            let Some(voice) = rest.first_mut().filter(|voice| voice.sfx.is_some()) else {
                continue;
            };
            voice.spatialize(hearing, &self.settings);
            if voice.lasting != Lasting::Static || voice.volumes == Volumes::SILENT {
                continue;
            }
            if let Some(same) = before.iter_mut().find(|other| other.sfx == voice.sfx) {
                same.volumes.left = same.volumes.left.saturating_add(voice.volumes.left);
                same.volumes.right = same.volumes.right.saturating_add(voice.volumes.right);
                voice.volumes = Volumes::SILENT;
            }
        }
    }

    /// `S_PaintChannels`: every voice's next moments added to `buffer`.
    pub(crate) fn paint(&mut self, table: &mut SoundTable, buffer: &mut [(i32, i32)]) {
        for voice in self.ambient.iter_mut().chain(&mut self.voices) {
            let Some(sfx) = voice.sfx else {
                continue;
            };
            table.load(sfx);
            if let Some(data) = table.data(sfx) {
                voice.paint(data, buffer);
            }
        }
        let loudness = volume(VOLUME_SCALE * self.settings.master_volume);
        let ear = |sample: i16| i32::from(sample).saturating_mul(loudness) >> VOLUME_BITS;
        for pair in buffer {
            let Some((left, right)) = self.queued.pop_front() else {
                break;
            };
            pair.0 = pair.0.saturating_add(ear(left));
            pair.1 = pair.1.saturating_add(ear(right));
        }
    }

    /// `S_RawAudio`: `samples` of a program's own making, played after those that wait. When
    /// more than [`LONGEST_QUEUE`] seconds wait, they are dropped first.
    pub(crate) fn queue(&mut self, rate: u32, channels: Channels, samples: &[i16]) {
        let recording = Recording {
            rate,
            channels,
            samples: Samples::Sixteen(samples.to_vec()),
            loopstart: None,
        };
        let data = SoundData::of_recording(&recording, self.speed, Resampling::Nearest);
        let longest = usize::try_from(self.speed.saturating_mul(LONGEST_QUEUE)).unwrap_or(0);
        if self.queued.len() > longest {
            self.queued.clear();
        }
        self.queued.extend((0..data.length()).map(|at| {
            let (left, right) = data.moment(SamplePos::new(at));
            let ear = |sample| i16::try_from(sample).unwrap_or_default();
            (ear(left), ear(right))
        }));
    }

    /// `S_RawAudioQueued`: the seconds of samples that wait.
    pub(crate) fn queued_time(&self) -> f32 {
        self.seconds(self.queued.len())
    }

    /// How long `moments` last.
    fn seconds(&self, moments: usize) -> f32 {
        int_to_float(i32::try_from(moments).unwrap_or(i32::MAX))
            / int_to_float(i32::try_from(self.speed).unwrap_or(i32::MAX))
    }

    /// The voice that plays a sound of `entity` on `channel`.
    fn playing(&self, entity: SoundEntity, channel: i32) -> Option<&Voice> {
        self.voices
            .iter()
            .find(|voice| voice.plays(entity, channel))
    }

    /// The sound that `entity` plays on `channel`.
    pub(crate) fn sound_on(&self, entity: SoundEntity, channel: i32) -> Option<SfxId> {
        self.playing(entity, channel)?.sfx
    }

    /// `S_GetSoundTime`: how far into its sound a channel is, in seconds at the normal rate.
    pub(crate) fn time_of(&self, entity: SoundEntity, channel: i32) -> Option<f32> {
        let voice = self.playing(entity, channel)?;
        Some(self.seconds(moment(voice.pos)))
    }

    /// `S_GetChannelLevel`: how loud the sound itself is where a channel is in it, 0 to 1.
    pub(crate) fn level_of(
        &self,
        table: &SoundTable,
        entity: SoundEntity,
        channel: i32,
    ) -> Option<f32> {
        let voice = self.playing(entity, channel)?;
        let data = table.data(voice.sfx?)?;
        if voice.pos < 0 || voice.pos >= place(data.length()) {
            return Some(0.0);
        }
        Some(data.level(SamplePos::new(moment(voice.pos))))
    }
}

#[cfg(test)]
mod tests;

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/snd_mem.c, S_LoadSound, ResampleSfx
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/snd_dma.c, S_FindName, S_PrecacheSound
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/snd_mem.c, S_LoadSoundWorker, ResampleSfx, SND_ResampleStream

//! The sounds the mixer plays (`docs/spec/engine/sound.md` SND-1): known by name, loaded
//! through the game filesystem and resampled to the output rate. FTEQW finds and reads more
//! kinds of file (SND-7).

use std::fmt;

use qc_vm::convert::{double_to_int, double_to_long, int_to_float};
use qs_wav::{Channels, Recording};

use crate::music::{MusicStream as _, Read};
use crate::ogg::{OggError, OggStream};

/// The fraction bits of the resampler's fixed-point step: `stepscale * 256`, `>> 8` (SND-1.6).
const FRAC_BITS: u32 = 8;
/// A step of one in that fixed point, `1 << FRAC_BITS`.
const FRAC_ONE: f32 = 256.0;
/// A 16-bit sample's high byte, the 8-bit sample it makes (SND-1.6).
const HIGH_BYTE_SHIFT: u32 = 8;

/// The most sounds the table knows (SND-1.3).
pub const SND_MAX_SFX: usize = 512;

/// The longest sound name, `MAX_QPATH - 1` (SND-1.3).
pub const SND_MAX_NAME: usize = 63;

/// The most sounds that FTEQW knows, `MAX_SFX`.
const FTEQW_MOST_SOUNDS: usize = 8192;
/// The longest name of one, `MAX_OSPATH - 1`.
const FTEQW_LONGEST_NAME: usize = 1023;
/// Where FTEQW looks for a sound's file, in order.
const FTEQW_FOLDERS: [&str; 2] = ["sound/", ""];
/// The kinds of file that it tries when the named one is missing.
const FTEQW_KINDS: [&str; 2] = ["wav", "ogg"];
/// The start of a name that says the whole path.
const WHOLE_PATH: &str = "../";
/// The first bytes of an Ogg file.
const OGG_MAGIC: &[u8] = b"OggS";
/// The samples of an Ogg file that are read at a time.
const OGG_PART: usize = 4096;
/// The bits after the point of a place in a file that is made to fit the output's rate.
const PLACE_BITS: u32 = 16;
/// A place of one, `1 << PLACE_BITS`.
const PLACE_ONE: f64 = 65536.0;
/// The bits of a place that are after the point.
const PLACE_FRACTION: i64 = 0xffff;

/// The most moments that a sound is made to fit (SND-1.7): over 20 minutes of them.
const MOST_MOMENTS: usize = 1 << 26;

/// A sound that is longer than [`MOST_MOMENTS`] at the output's rate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TooLong {
    moments: usize,
}

impl TooLong {
    const fn checked(moments: usize) -> Result<usize, Self> {
        if moments > MOST_MOMENTS {
            Err(Self { moments })
        } else {
            Ok(moments)
        }
    }
}

impl fmt::Display for TooLong {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { moments } = self;
        write!(
            f,
            "{moments} samples at the output's rate, more than {MOST_MOMENTS}"
        )
    }
}

impl std::error::Error for TooLong {}

/// Whose rules the sounds and the channels follow.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SoundRules {
    /// id's (SND-1 to SND-5).
    #[default]
    Id,
    /// FTEQW's (SND-7).
    Fteqw,
}

/// How a recording is made to fit the output's rate (SND-7.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Resampling {
    /// A sample between two is a mix of them, when there are to be more samples than before.
    Smooth,
    /// A sample between two is the one before.
    Nearest,
}

/// The width of a sound's samples (SND-1.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Width {
    /// One byte, signed, as `ResampleSfx` stores an 8-bit file's samples.
    Eight,
    /// Two bytes, little-endian signed.
    Sixteen,
}

/// A sound's samples at the output rate.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Samples {
    /// 8-bit samples, each `byte - 128` of the file (SND-1.6).
    Eight(Vec<i8>),
    /// 16-bit samples.
    Sixteen(Vec<i16>),
}

/// A loaded sound: `sfxcache_t` after `ResampleSfx` (SND-1.5, SND-1.6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoundData {
    /// The number of samples at the output rate.
    length: usize,
    /// The sample the sound loops back to, or `None` for a sound that stops.
    loopstart: Option<usize>,
    samples: Samples,
    channels: Channels,
}

impl SoundData {
    /// `ResampleSfx` of FTEQW: `recording` at `speed` moments per second (SND-7.2).
    pub(crate) fn of_recording(recording: &Recording, speed: u32) -> Result<Self, TooLong> {
        let channels = recording.channels.count();
        let scale = f64::from(speed) / f64::from(recording.rate);
        let held = match &recording.samples {
            qs_wav::Samples::Eight(samples) => samples.len(),
            qs_wav::Samples::Sixteen(samples) => samples.len(),
        }
        .checked_div(channels)
        .unwrap_or(0);
        let fit = |moments: usize| {
            let moments = f64::from(u32::try_from(moments).unwrap_or(u32::MAX));
            usize::try_from(double_to_long(moments * scale)).unwrap_or(0)
        };
        let length = TooLong::checked(fit(held))?;
        let fitting = Fitting {
            length,
            held,
            channels,
            step: double_to_long((PLACE_ONE / scale).floor()),
            resampling: if speed > recording.rate {
                Resampling::Smooth
            } else {
                Resampling::Nearest
            },
            whole: double_to_long(scale.floor()),
        };
        Ok(Self {
            length,
            loopstart: recording.loopstart.map(fit),
            samples: match &recording.samples {
                qs_wav::Samples::Eight(samples) => Samples::Eight(fitting.of(samples)),
                qs_wav::Samples::Sixteen(samples) => Samples::Sixteen(fitting.of(samples)),
            },
            channels: recording.channels,
        })
    }

    /// The samples of the left and the right ear at `at`, as 16-bit ones; 0 past the end.
    pub(crate) fn moment(&self, at: SamplePos) -> (i64, i64) {
        let first = self.first(at);
        let sample = |index: usize| match &self.samples {
            Samples::Eight(samples) => {
                i64::from(samples.get(index).copied().unwrap_or(0)) << HIGH_BYTE_SHIFT
            }
            Samples::Sixteen(samples) => i64::from(samples.get(index).copied().unwrap_or(0)),
        };
        let left = sample(first);
        match self.channels {
            Channels::One => (left, left),
            Channels::Two => (left, sample(first.saturating_add(1))),
        }
    }

    /// Whether a place between two samples is played as a mix of them (SND-7.6).
    pub(crate) const fn is_smoothed(&self) -> bool {
        matches!(
            (&self.samples, self.channels),
            (Samples::Sixteen(_), Channels::One)
        )
    }

    /// A sound of `wav`'s samples resampled to `speed` samples per second, `ResampleSfx`
    /// (SND-1.5, SND-1.6): `stepscale = rate / speed`, the output count and the loop start
    /// each truncated after the division, and each output sample read at `(i * fracstep) >> 8`
    /// with `fracstep = (int) (stepscale * 256)`.
    ///
    /// `speed` is the output rate in samples per second; a `wav` with other than one channel
    /// is refused by [`SoundTable::load`], not here.
    ///
    /// # Errors
    ///
    /// The sound would be too long (SND-1.7).
    pub fn resample(wav: &qs_wav::Sound<'_>, speed: u32) -> Result<Self, TooLong> {
        let rate = int_to_float(wav.info.rate);
        let stepscale = rate / int_to_float(i32::try_from(speed).unwrap_or(i32::MAX));
        let count = |samples: i32| {
            let scaled = int_to_float(samples) / stepscale;
            usize::try_from(double_to_int(f64::from(scaled))).unwrap_or(0)
        };
        let length = TooLong::checked(count(wav.info.samples))?;
        let loopstart = if wav.info.loopstart == qs_wav::WAV_NO_LOOP {
            None
        } else {
            Some(count(wav.info.loopstart))
        };
        // SND-1.6: `fracstep = stepscale * 256`, stored in an int.
        let fracstep = double_to_int(f64::from(stepscale * FRAC_ONE));
        // Reserve no more than the file holds: a low rate makes `length` many times it.
        let held = usize::try_from(wav.info.samples).unwrap_or(0);
        let mut samplefrac = 0_i32;
        let source = |samplefrac: i32| {
            // `srcsample = samplefrac >> 8`; a negative one (a rate too high for an int)
            // reads nothing, as the sample is silence past the data.
            usize::try_from(samplefrac >> FRAC_BITS).unwrap_or(usize::MAX)
        };
        let samples = match wav.info.width {
            1 => {
                let mut out = Vec::with_capacity(length.min(held));
                for _ in 0..length {
                    let sample = wav.sample(source(samplefrac));
                    samplefrac = samplefrac.wrapping_add(fracstep);
                    // SND-1.6: `((signed char *) sc->data)[i] = sample >> 8`.
                    let [high, _] = (sample >> HIGH_BYTE_SHIFT).to_le_bytes();
                    out.push(i8::from_le_bytes([high]));
                }
                Samples::Eight(out)
            }
            _ => {
                let mut out = Vec::with_capacity(length.min(held));
                for _ in 0..length {
                    out.push(wav.sample(source(samplefrac)));
                    samplefrac = samplefrac.wrapping_add(fracstep);
                }
                Samples::Sixteen(out)
            }
        };
        Ok(Self {
            length,
            loopstart,
            samples,
            channels: Channels::One,
        })
    }

    /// The number of samples.
    #[must_use]
    pub const fn length(&self) -> usize {
        self.length
    }

    /// The sample the sound loops back to, `None` for a sound that stops (SND-5.2).
    #[must_use]
    pub const fn loopstart(&self) -> Option<usize> {
        self.loopstart
    }

    /// The samples' width (SND-5.3).
    #[must_use]
    pub const fn width(&self) -> Width {
        match self.samples {
            Samples::Eight(_) => Width::Eight,
            Samples::Sixteen(_) => Width::Sixteen,
        }
    }

    /// Where the samples of the moment `at` start.
    const fn first(&self, at: SamplePos) -> usize {
        at.0.saturating_mul(self.channels.count())
    }

    /// The 8-bit sample at `at`, 0 past the end; `None` for a 16-bit sound.
    #[must_use]
    pub fn sample_8(&self, at: SamplePos) -> Option<i8> {
        match &self.samples {
            Samples::Eight(samples) => Some(samples.get(self.first(at)).copied().unwrap_or(0)),
            Samples::Sixteen(_) => None,
        }
    }

    /// The 16-bit sample at `at`, 0 past the end; `None` for an 8-bit sound.
    #[must_use]
    pub fn sample_16(&self, at: SamplePos) -> Option<i16> {
        match &self.samples {
            Samples::Sixteen(samples) => Some(samples.get(self.first(at)).copied().unwrap_or(0)),
            Samples::Eight(_) => None,
        }
    }
}

/// How a recording's samples are made to fit another rate.
struct Fitting {
    /// The moments there are to be.
    length: usize,
    /// The moments there are.
    held: usize,
    channels: usize,
    /// The place in the recording that each moment is after the one before.
    step: i64,
    resampling: Resampling,
    /// The last moments, which are not mixed.
    whole: i64,
}

impl Fitting {
    /// `SND_ResampleStream`.
    fn of<T: Copy + Default + Into<i64> + TryFrom<i64>>(&self, samples: &[T]) -> Vec<T> {
        let mut out = Vec::with_capacity(
            self.length
                .min(samples.len().saturating_mul(self.channels))
                .saturating_mul(self.channels),
        );
        let mixed = i64::try_from(self.length)
            .unwrap_or(i64::MAX)
            .saturating_sub(self.whole);
        let mut place = 0_i64;
        for moment in 0..self.length {
            let at = usize::try_from(place >> PLACE_BITS).unwrap_or(usize::MAX);
            let first = at.saturating_mul(self.channels);
            let after = place & PLACE_FRACTION;
            for channel in 0..self.channels {
                let index = first.saturating_add(channel);
                let sample = samples.get(index).copied().unwrap_or_default();
                let next = (at.saturating_add(1) < self.held)
                    .then(|| samples.get(index.saturating_add(self.channels)).copied())
                    .flatten();
                let mix = match (self.resampling, next) {
                    (Resampling::Smooth, Some(next))
                        if i64::try_from(moment).is_ok_and(|moment| moment < mixed) =>
                    {
                        let mix = PLACE_FRACTION
                            .saturating_sub(after)
                            .saturating_mul(sample.into())
                            .saturating_add(after.saturating_mul(next.into()));
                        T::try_from(mix >> PLACE_BITS).unwrap_or_default()
                    }
                    (Resampling::Smooth | Resampling::Nearest, _) => sample,
                };
                out.push(mix);
            }
            place = place.saturating_add(self.step);
        }
        out
    }
}

/// A sample's place in a sound, from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SamplePos(usize);

impl SamplePos {
    /// Sample `index`.
    #[must_use]
    pub const fn new(index: usize) -> Self {
        Self(index)
    }

    /// Its index.
    #[must_use]
    pub const fn get(self) -> usize {
        self.0
    }
}

/// A sound the table knows, by index (SND-1.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SfxId(usize);

impl SfxId {
    /// The index in the table.
    #[must_use]
    pub const fn index(self) -> usize {
        self.0
    }
}

/// Why a sound could not be known or loaded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SoundError {
    /// `Sound name too long: <name>` (SND-1.3).
    NameTooLong(String),
    /// `S_FindName: out of sfx_t` (SND-1.3).
    OutOfSfx,
}

impl fmt::Display for SoundError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NameTooLong(name) => write!(f, "Sound name too long: {name}"),
            Self::OutOfSfx => f.write_str("S_FindName: out of sfx_t"),
        }
    }
}

impl std::error::Error for SoundError {}

/// What loading a sound's file came to (SND-1.4), kept for the console.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Loaded {
    /// The sound has its data.
    Data,
    /// `Couldn't load sound/<name>`.
    Missing,
    /// `<name> is a stereo sample`.
    Stereo,
    /// The file is not a sound the engine reads (WAV-3).
    Refused(String),
}

/// One known sound.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Sfx {
    name: String,
    data: Option<SoundData>,
    loaded: Option<Loaded>,
}

/// Gives the bytes of a file of the game filesystem by its path, `COM_LoadFile`.
pub type Reader = Box<dyn FnMut(&str) -> Option<Vec<u8>>>;

/// The sounds the engine knows, `known_sfx` (SND-1.3), and their data (SND-1.4), loaded
/// through the game filesystem when a sound is precached or first played.
pub struct SoundTable {
    sfx: Vec<Sfx>,
    /// The output rate the data is resampled to (SND-1.5).
    speed: u32,
    read: Reader,
    rules: SoundRules,
}

impl fmt::Debug for SoundTable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SoundTable")
            .field("sfx", &self.sfx)
            .field("speed", &self.speed)
            .finish_non_exhaustive()
    }
}

impl SoundTable {
    /// An empty table whose sounds are read through `read` and resampled to `speed` samples
    /// per second.
    #[must_use]
    pub fn new(speed: u32, read: Reader) -> Self {
        Self {
            sfx: Vec::new(),
            speed,
            read,
            rules: SoundRules::Id,
        }
    }

    /// The table with sounds as `rules` have them.
    #[must_use]
    pub fn with_rules(mut self, rules: SoundRules) -> Self {
        self.rules = rules;
        self
    }

    /// The longest name of a sound, and the most sounds.
    const fn limits(&self) -> (usize, usize) {
        match self.rules {
            SoundRules::Id => (SND_MAX_NAME, SND_MAX_SFX),
            SoundRules::Fteqw => (FTEQW_LONGEST_NAME, FTEQW_MOST_SOUNDS),
        }
    }

    /// `S_FindName`: the sound named `name`, known from now on (SND-1.3).
    ///
    /// # Errors
    ///
    /// [`SoundError::NameTooLong`] past [`SND_MAX_NAME`] bytes; [`SoundError::OutOfSfx`] for
    /// a new name once [`SND_MAX_SFX`] are known.
    pub fn find(&mut self, name: &str) -> Result<SfxId, SoundError> {
        let (longest, most) = self.limits();
        if name.len() > longest {
            return Err(SoundError::NameTooLong(name.to_owned()));
        }
        if let Some(index) = self.sfx.iter().position(|sfx| sfx.name == name) {
            return Ok(SfxId(index));
        }
        if self.sfx.len() == most {
            return Err(SoundError::OutOfSfx);
        }
        self.sfx.push(Sfx {
            name: name.to_owned(),
            data: None,
            loaded: None,
        });
        Ok(SfxId(self.sfx.len().saturating_sub(1)))
    }

    /// `S_PrecacheSound` with `precache` 1: the sound named `name`, loaded (SND-1.3,
    /// SND-1.4).
    ///
    /// # Errors
    ///
    /// As [`SoundTable::find`]. A file that is missing or not playable is not an error: the
    /// sound is known without data and [`SoundTable::loaded`] says why.
    pub fn precache(&mut self, name: &str) -> Result<SfxId, SoundError> {
        let id = self.find(name)?;
        self.load(id);
        Ok(id)
    }

    /// `S_LoadSound`: loads `id`'s data if it was never tried (SND-1.4), as every start of a
    /// sound does (SND-2.4, SND-4.2, SND-5.2).
    pub fn load(&mut self, id: SfxId) {
        let Some(sfx) = self.sfx.get_mut(id.0) else {
            return;
        };
        if sfx.loaded.is_some() {
            return;
        }
        match self.rules {
            SoundRules::Id => {}
            SoundRules::Fteqw => {
                let (data, loaded) = match read_fteqw(&mut self.read, &sfx.name) {
                    None => (None, Loaded::Missing),
                    Some(Ok(recording)) => match SoundData::of_recording(&recording, self.speed) {
                        Ok(data) => (Some(data), Loaded::Data),
                        Err(why) => (None, Loaded::Refused(why.to_string())),
                    },
                    Some(Err(why)) => (None, Loaded::Refused(why)),
                };
                sfx.data = data;
                sfx.loaded = Some(loaded);
                return;
            }
        }
        let path = qs_wav::s_load_sound_path(&sfx.name);
        let Some(bytes) = (self.read)(&path) else {
            sfx.loaded = Some(Loaded::Missing);
            return;
        };
        match qs_wav::s_load_sound(&bytes) {
            Ok(wav) => match SoundData::resample(&wav, self.speed) {
                Ok(data) => {
                    sfx.data = Some(data);
                    sfx.loaded = Some(Loaded::Data);
                }
                Err(why) => sfx.loaded = Some(Loaded::Refused(why.to_string())),
            },
            Err(qs_wav::WavError::Stereo { .. }) => sfx.loaded = Some(Loaded::Stereo),
            Err(error) => sfx.loaded = Some(Loaded::Refused(error.to_string())),
        }
    }

    /// `id`'s data, `None` until it is loaded or when it could not be.
    #[must_use]
    pub fn data(&self, id: SfxId) -> Option<&SoundData> {
        self.sfx.get(id.0)?.data.as_ref()
    }

    /// What loading `id` came to, `None` before it was tried.
    #[must_use]
    pub fn loaded(&self, id: SfxId) -> Option<&Loaded> {
        self.sfx.get(id.0)?.loaded.as_ref()
    }

    /// The output rate the data is resampled to.
    #[must_use]
    pub const fn speed(&self) -> u32 {
        self.speed
    }

    /// `id`'s name.
    #[must_use]
    pub fn name(&self, id: SfxId) -> Option<&str> {
        self.sfx.get(id.0).map(|sfx| sfx.name.as_str())
    }

    /// How many sounds are known.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.sfx.len()
    }

    /// Whether no sound is known.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.sfx.is_empty()
    }
}

/// The file of the sound `name` by the search of FTEQW's `S_LoadSoundWorker` (SND-7.1), read.
fn read_fteqw(read: &mut Reader, name: &str) -> Option<Result<Recording, String>> {
    if name.starts_with('*') {
        return None;
    }
    let paths: Vec<String> = match name.strip_prefix(WHOLE_PATH) {
        Some(path) => vec![path.to_owned()],
        None => FTEQW_FOLDERS
            .iter()
            .map(|folder| format!("{folder}{name}"))
            .collect(),
    };
    let bytes = paths.iter().find_map(|path| {
        let (stem, kind) = match path.rsplit_once('.') {
            Some((stem, kind)) if !kind.contains('/') => (stem, kind),
            _ => (path.as_str(), ""),
        };
        read(path).or_else(|| {
            FTEQW_KINDS
                .iter()
                .filter(|other| **other != kind)
                .find_map(|other| read(&format!("{stem}.{other}")))
        })
    })?;
    if bytes.starts_with(OGG_MAGIC) {
        return Some(read_ogg(bytes).map_err(|error| error.to_string()));
    }
    Some(Recording::read(&bytes).map_err(|error| error.to_string()))
}

/// Every sample of an Ogg Vorbis file.
fn read_ogg(bytes: Vec<u8>) -> Result<Recording, OggError> {
    let mut stream = OggStream::new(bytes)?;
    let mut samples = Vec::new();
    let mut part = vec![0; OGG_PART];
    while let Read::Samples(count) = stream.read(&mut part) {
        samples.extend_from_slice(part.get(..count).unwrap_or_default());
    }
    Ok(Recording {
        rate: stream.rate(),
        channels: match stream.channels() {
            1 => Channels::One,
            _ => Channels::Two,
        },
        samples: qs_wav::Samples::Sixteen(samples),
        loopstart: None,
    })
}

/// The longest sound is not refused, and a longer one is (SND-1.7).
#[cfg(test)]
pub(crate) fn check_longest() {
    assert_eq!(TooLong::checked(MOST_MOMENTS), Ok(MOST_MOMENTS));
    assert!(TooLong::checked(MOST_MOMENTS + 1).is_err());
}

/// The resampler's fixed-point step agrees with its shift.
#[cfg(test)]
pub(crate) fn check_scales() {
    assert_eq!(FRAC_ONE.to_bits(), f32::from(1_u16 << FRAC_BITS).to_bits());
}

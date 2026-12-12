// SPDX-License-Identifier: GPL-3.0-or-later

//! Hexen II's MIDI music, `midi/<name>.mid` (`docs/spec/hexen2.md` H2-18.15, H2-18.16): a
//! standard MIDI file played as a [`MusicStream`] by `rustysynth`'s sequencer and synthesizer
//! with the General MIDI SoundFont this crate bundles, GeneralUser GS. uHexen2 sends a song to
//! the system's MIDI device or to a patch set the player installs; the synthesizer and the font
//! are this host's own, so the music plays with no setup.

use std::fmt;
use std::sync::{Arc, LazyLock};

use rustysynth::{
    MidiFile, MidiFileError, MidiFileSequencer, SoundFont, Synthesizer, SynthesizerError,
    SynthesizerSettings,
};

use crate::music::{MusicStream, Read, SND_CD_RATE};

/// GeneralUser GS v2.0.3 by S. Christian Collins (`assets/GeneralUser-GS-LICENSE.txt`).
const GENERAL_USER_GS: &[u8] = include_bytes!("../assets/GeneralUser-GS.sf2");

/// The bundled SoundFont, read once on the first song: `None` if it does not read, which its
/// test rules out.
static SOUND_FONT: LazyLock<Option<Arc<SoundFont>>> = LazyLock::new(|| {
    let mut font = GENERAL_USER_GS;
    SoundFont::new(&mut font).map(Arc::new).ok()
});

/// The rate a song is rendered at, a CD's (H2-18.16).
pub const SND_MIDI_RATE: u32 = SND_CD_RATE;
/// [`SND_MIDI_RATE`] as the synthesizer takes it, so the rate the stream reports is the one
/// it renders at.
#[expect(
    clippy::cast_possible_wrap,
    clippy::as_conversions,
    reason = "a const conversion: SND_MIDI_RATE, 44100, is far below i32::MAX"
)]
const SYNTH_RATE: i32 = SND_MIDI_RATE as i32;

/// A sample of the synthesizer's, from -1 to 1, scaled to 16 bits.
const SAMPLE_SCALE: f32 = 32767.0;

/// `MThd`, a standard MIDI file's header chunk.
const HEADER_CHUNK: [u8; 4] = *b"MThd";
/// The header chunk's length, 6.
const HEADER_LENGTH: i32 = 6;
/// `MTrk`, a track chunk.
const TRACK_CHUNK: [u8; 4] = *b"MTrk";
/// A status byte's top bit; a byte without it is running status's first data byte.
const STATUS_BIT: u8 = 0x80;
/// A status byte's command bits.
const COMMAND_BITS: u8 = 0xF0;
/// Program change, one data byte.
const PROGRAM_CHANGE: u8 = 0xC0;
/// Channel pressure, one data byte.
const CHANNEL_PRESSURE: u8 = 0xD0;
/// A system exclusive message, its length then its bytes.
const SYSEX: u8 = 0xF0;
/// An escaped system exclusive message, its length then its bytes.
const SYSEX_ESCAPE: u8 = 0xF7;
/// A meta event: its type, its length, its bytes.
const META: u8 = 0xFF;
/// The end-of-track meta event.
const META_END_OF_TRACK: u8 = 0x2F;
/// A variable-length number's continuation bit.
const MORE_BIT: u8 = 0x80;
/// A variable-length number's value bits.
const VALUE_BITS: u8 = 0x7F;
/// How many value bits each byte of a variable-length number holds.
const VALUE_BITS_PER_BYTE: u32 = 7;
/// The most bytes of a variable-length number `rustysynth` reads.
const MOST_NUMBER_BYTES: usize = 4;
/// The sequencer loops the song itself: at its end it starts again with `note_off_all(false)`,
/// which lets the sounding notes go without cutting them, where a rewind resets the
/// synthesizer and cuts them.
const LOOP: bool = true;

/// Why a MIDI file cannot be played (H2-18.16).
#[derive(Debug)]
pub enum MidiError {
    /// The bundled SoundFont did not read.
    SoundFont,
    /// The file breaks the shape of a standard MIDI file.
    Malformed(Malformed),
    /// `rustysynth` refused the file.
    File(MidiFileError),
    /// `rustysynth` refused the synthesizer's settings.
    Synthesizer(SynthesizerError),
}

/// Where a MIDI file breaks the shape `rustysynth` reads, checked before it reads the file so
/// a crafted one is refused, not left to overflow its tick count or to allocate a negative
/// length's gigabytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Malformed {
    /// The file ends inside a chunk or an event.
    Truncated,
    /// The first chunk is not `MThd` of length 6.
    Header,
    /// A track chunk is not `MTrk`.
    Track,
    /// A variable-length number runs past four bytes.
    Number,
    /// A track's ticks pass what a 32-bit count holds.
    Ticks,
    /// A track chunk's length is negative.
    TrackLength,
    /// The header counts no track, so there is nothing to play.
    NoTracks,
    /// The header's division is not a positive number of ticks a quarter note: 0, which
    /// makes every event's time not a number, or a negative SMPTE frame rate, which
    /// `rustysynth` reads as negative ticks.
    Division,
}

impl fmt::Display for MidiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SoundFont => f.write_str("the bundled SoundFont does not read"),
            Self::Malformed(malformed) => write!(f, "not a standard MIDI file: {malformed}"),
            Self::File(error) => write!(f, "not a MIDI file the synthesizer reads: {error}"),
            Self::Synthesizer(error) => write!(f, "the synthesizer: {error}"),
        }
    }
}

impl fmt::Display for Malformed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Truncated => "it ends inside a chunk",
            Self::Header => "no MThd header of length 6",
            Self::Track => "a track chunk is not MTrk",
            Self::Number => "a number runs past four bytes",
            Self::Ticks => "a track runs past 2^31 ticks",
            Self::TrackLength => "a track's length is negative",
            Self::NoTracks => "it has no track",
            Self::Division => "its division is not ticks a quarter note",
        })
    }
}

impl std::error::Error for MidiError {}

impl From<Malformed> for MidiError {
    fn from(malformed: Malformed) -> Self {
        Self::Malformed(malformed)
    }
}

/// A MIDI file's bytes read from the start, as `rustysynth`'s reader takes them.
struct Walk<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Walk<'_> {
    fn byte(&mut self) -> Result<u8, Malformed> {
        let byte = *self.bytes.get(self.at).ok_or(Malformed::Truncated)?;
        self.skip(1)?;
        Ok(byte)
    }

    fn skip(&mut self, count: usize) -> Result<(), Malformed> {
        self.at = self
            .at
            .checked_add(count)
            .filter(|&end| end <= self.bytes.len())
            .ok_or(Malformed::Truncated)?;
        Ok(())
    }

    fn four(&mut self) -> Result<[u8; 4], Malformed> {
        Ok([self.byte()?, self.byte()?, self.byte()?, self.byte()?])
    }

    fn big_i32(&mut self) -> Result<i32, Malformed> {
        Ok(i32::from_be_bytes(self.four()?))
    }

    fn big_i16(&mut self) -> Result<i16, Malformed> {
        Ok(i16::from_be_bytes([self.byte()?, self.byte()?]))
    }

    /// A variable-length number: seven bits a byte, high first, at most four bytes.
    fn number(&mut self) -> Result<u32, Malformed> {
        let mut value = 0_u32;
        for _ in 0..MOST_NUMBER_BYTES {
            let byte = self.byte()?;
            value = value.wrapping_shl(VALUE_BITS_PER_BYTE) | u32::from(byte & VALUE_BITS);
            if byte & MORE_BIT == 0 {
                return Ok(value);
            }
        }
        Err(Malformed::Number)
    }

    /// Skips a length, as a variable-length number, and the bytes it counts.
    fn skip_counted(&mut self) -> Result<(), Malformed> {
        let count = self.number()?;
        self.skip(usize::try_from(count).map_err(|_| Malformed::Truncated)?)
    }

    /// The whole file, chunk by chunk and event by event as `rustysynth`'s `MidiFile` reads it.
    fn check(mut self) -> Result<(), Malformed> {
        if self.four()? != HEADER_CHUNK || self.big_i32()? != HEADER_LENGTH {
            return Err(Malformed::Header);
        }
        // The format, which `rustysynth` checks itself.
        self.skip(2)?;
        let tracks = self.big_i16()?;
        if tracks <= 0 {
            return Err(Malformed::NoTracks);
        }
        if self.big_i16()? <= 0 {
            return Err(Malformed::Division);
        }
        for _ in 0..tracks {
            self.check_track()?;
        }
        Ok(())
    }

    /// One track chunk, to its end-of-track event and past the rest of its length.
    fn check_track(&mut self) -> Result<(), Malformed> {
        if self.four()? != TRACK_CHUNK {
            return Err(Malformed::Track);
        }
        let length = usize::try_from(self.big_i32()?).map_err(|_| Malformed::TrackLength)?;
        let start = self.at;
        let mut ticks = 0_i32;
        let mut running = 0_u8;
        loop {
            let delta = i32::try_from(self.number()?).map_err(|_| Malformed::Ticks)?;
            ticks = ticks.checked_add(delta).ok_or(Malformed::Ticks)?;
            let first = self.byte()?;
            if first & STATUS_BIT == 0 {
                // Running status: `first` is the first data byte, and the status stays.
                match running & COMMAND_BITS {
                    PROGRAM_CHANGE | CHANNEL_PRESSURE => {}
                    _ => self.skip(1)?,
                }
                continue;
            }
            match first {
                SYSEX | SYSEX_ESCAPE => self.skip_counted()?,
                META => match self.byte()? {
                    META_END_OF_TRACK => {
                        self.skip(1)?;
                        let read = self.at.saturating_sub(start);
                        return self.skip(length.saturating_sub(read));
                    }
                    _ => self.skip_counted()?,
                },
                _ => match first & COMMAND_BITS {
                    PROGRAM_CHANGE | CHANNEL_PRESSURE => self.skip(1)?,
                    _ => self.skip(2)?,
                },
            }
            running = first;
        }
    }
}

/// A MIDI file being played: its events, kept for a rewind, and the sequencer playing them on
/// the bundled SoundFont, looping (H2-18.16).
pub struct MidiStream {
    file: Arc<MidiFile>,
    sequencer: MidiFileSequencer,
    left: Vec<f32>,
    right: Vec<f32>,
}

impl MidiStream {
    /// Reads the bundled SoundFont on a thread of its own, so the first song does not stall
    /// the frame that starts it; a song started before it finishes waits for it.
    ///
    /// # Errors
    ///
    /// The thread does not start; the first song then reads the SoundFont itself.
    pub fn prepare() -> std::io::Result<()> {
        std::thread::Builder::new()
            .name("soundfont".to_owned())
            .spawn(|| LazyLock::force(&SOUND_FONT).is_some())
            .map(drop)
    }

    /// The standard MIDI file `bytes` ready to play from its start.
    ///
    /// # Errors
    ///
    /// [`MidiError::Malformed`] when the bytes break a standard MIDI file's shape,
    /// [`MidiError::File`] when `rustysynth` does not read them, and [`MidiError::SoundFont`]
    /// or [`MidiError::Synthesizer`] when the synthesizer does not start.
    pub fn new(bytes: &[u8]) -> Result<Self, MidiError> {
        Walk { bytes, at: 0 }.check()?;
        let mut reader = bytes;
        let file = Arc::new(MidiFile::new(&mut reader).map_err(MidiError::File)?);
        let font = SOUND_FONT.as_ref().ok_or(MidiError::SoundFont)?;
        let synthesizer = Synthesizer::new(font, &SynthesizerSettings::new(SYNTH_RATE))
            .map_err(MidiError::Synthesizer)?;
        let mut sequencer = MidiFileSequencer::new(synthesizer);
        sequencer.play(&file, LOOP);
        Ok(Self {
            file,
            sequencer,
            left: Vec::new(),
            right: Vec::new(),
        })
    }
}

impl MusicStream for MidiStream {
    fn rate(&self) -> u32 {
        SND_MIDI_RATE
    }

    fn channels(&self) -> u16 {
        2
    }

    /// The next frames, left and right interleaved. The song never ends: past its last event
    /// it plays again from its start while the notes still sounding are let go and ring on.
    fn read(&mut self, out: &mut [i16]) -> Read {
        let (frames, _) = out.as_chunks_mut::<2>();
        self.left.resize(frames.len(), 0.0);
        self.right.resize(frames.len(), 0.0);
        self.sequencer.render(&mut self.left, &mut self.right);
        for (frame, (left, right)) in frames.iter_mut().zip(self.left.iter().zip(&self.right)) {
            *frame = [to_sample(*left), to_sample(*right)];
        }
        Read::Samples(frames.len().saturating_mul(2))
    }

    fn rewind(&mut self) -> bool {
        self.sequencer.play(&self.file, LOOP);
        true
    }
}

/// A synthesizer's sample as a 16-bit one, clipped to its range.
#[expect(
    clippy::cast_possible_truncation,
    reason = "clamped to i16's range first; `as` rounds toward zero and maps NaN to 0"
)]
fn to_sample(sample: f32) -> i16 {
    (sample * SAMPLE_SCALE).clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16
}

#[cfg(test)]
mod tests;

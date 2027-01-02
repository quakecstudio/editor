// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/snd_mem.c, GetWavinfo, FindNextChunk, FindChunk, S_LoadWavSound

//! The WAV files that FTEQW plays: one channel or two, and samples of 8 to 32 bits or of
//! floating point (WAV-4).

use core::fmt;

use qs_bytes::read_array;

use crate::{
    WAV_CHUNK_HEADER_SIZE, WAV_CUE_LOOPSTART_OFFSET, WAV_LIST_LENGTH_OFFSET, WAV_LIST_MARK_OFFSET,
    le_i16, le_i32,
};

/// The format tag of whole-number samples.
const FORMAT_PCM: u16 = 1;
/// The format tag of floating-point samples.
const FORMAT_FLOAT: u16 = 3;
/// The format tag that leaves the format to the chunk's extension.
const FORMAT_EXTENSIBLE: u16 = 0xfffe;
/// The least bytes of a `fmt ` chunk.
const FMT_LEAST: usize = 16;
/// The least bytes of a `cue ` chunk with a loop.
const CUE_LEAST: usize = 28;
/// The least bytes of a `LIST` chunk with a loop's length.
const LIST_LEAST: usize = 24;
/// The least size of an extension that names a format.
const EXTENSION_LEAST: i16 = 22;
/// Where `fmt ` holds its values, from the chunk's start.
const FMT_CHANNELS: usize = 10;
const FMT_RATE: usize = 12;
const FMT_BITS: usize = 22;
const FMT_EXTENSION_SIZE: usize = 24;
const FMT_SUBFORMAT: usize = 32;
/// The bytes after the first two of a subformat that is a plain format tag.
const SUBFORMAT_TAIL: [u8; 14] = *b"\x00\x00\x00\x00\x10\x00\x80\x00\x00\xaa\x00\x38\x9b\x71";
/// `WAVE` and the `RIFF` header before the first inner chunk.
const RIFF_HEADER: usize = 12;
const BITS_IN_BYTE: usize = 8;
/// The bytes of one sample of each width that is not one byte.
const TWO_BYTES: usize = 2;
const THREE_BYTES: usize = 3;
const FOUR_BYTES: usize = 4;
const EIGHT_BYTES: usize = 8;
/// What a floating-point sample of 1 becomes.
const FULL_SCALE: f64 = 32767.0;
/// The bit that turns a byte from 0 to 255 into one from -128 to 127.
const BYTE_SIGN: u8 = 0x80;

/// How many samples a recording has for each moment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Channels {
    /// One, for both ears.
    #[default]
    One,
    /// One for the left ear, then one for the right.
    Two,
}

impl Channels {
    /// The samples of one moment.
    #[must_use]
    pub const fn count(self) -> usize {
        match self {
            Self::One => 1,
            Self::Two => 2,
        }
    }
}

/// A recording's samples; those of two channels take turns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Samples {
    /// Of one byte.
    Eight(Vec<i8>),
    /// Of two bytes.
    Sixteen(Vec<i16>),
}

/// A WAV file as FTEQW reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recording {
    /// The moments in a second.
    pub rate: u32,
    /// The channels.
    pub channels: Channels,
    /// The samples.
    pub samples: Samples,
    /// The moment that the sound goes back to at its end.
    pub loopstart: Option<usize>,
}

/// Why FTEQW does not play a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordingError {
    /// It has no `RIFF` chunk that holds a `WAVE`.
    MissingRiff,
    /// Its `fmt ` chunk is missing or cut short.
    MissingFmt,
    /// It has no `data` chunk.
    MissingData,
    /// It has neither one channel nor two.
    Channels,
    /// Its samples have a width that is not read.
    Width(u16),
    /// Its samples are of a format that is not read.
    Format(u16),
    /// Its rate is 0 or below.
    Rate(i32),
}

impl fmt::Display for RecordingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingRiff => f.write_str("Missing RIFF/WAVE chunks"),
            Self::MissingFmt => f.write_str("Missing/truncated fmt chunk"),
            Self::MissingData => f.write_str("Missing data chunk"),
            Self::Channels => f.write_str("has an unsupported quantity of channels."),
            Self::Width(bits) => write!(f, "has an unsupported width ({bits} bits)."),
            Self::Format(format) => write!(f, "has an unsupported format ({format:#X})."),
            Self::Rate(rate) => write!(f, "has a bad sample rate ({rate})."),
        }
    }
}

impl core::error::Error for RecordingError {}

/// A chunk: where it starts, how many of its bytes the file holds, and where the next is.
#[derive(Clone, Copy, Debug)]
struct Chunk {
    start: usize,
    len: usize,
    next: usize,
}

/// The first chunk named `name` from `at`.
fn find_chunk(wav: &[u8], mut at: usize, name: [u8; 4]) -> Option<Chunk> {
    loop {
        let left = wav
            .len()
            .checked_sub(at)?
            .checked_sub(WAV_CHUNK_HEADER_SIZE)?;
        let len = usize::try_from(le_i32(wav, at.checked_add(FOUR_BYTES)?)?)
            .ok()?
            .min(left);
        let end = at.checked_add(WAV_CHUNK_HEADER_SIZE)?.checked_add(len)?;
        // The byte that fills a chunk of odd length up.
        let next = if len & 1 == 1 && end < wav.len() {
            end.checked_add(1)?
        } else {
            end
        };
        if read_array(wav, at) == Some(name) {
            return Some(Chunk {
                start: at,
                len,
                next,
            });
        }
        at = next;
    }
}

/// An unsigned value of two bytes at `at`.
fn le_u16(wav: &[u8], at: usize) -> Option<u16> {
    read_array(wav, at).map(u16::from_le_bytes)
}

/// The moment a file's sound goes back to, and how many moments are played when it says so.
struct Loop {
    start: i32,
    length: Option<i32>,
}

/// The loop of the `cue ` chunk, and its length from the `LIST` chunk after it.
fn read_loop(wav: &[u8], from: usize) -> Option<Loop> {
    let cue = find_chunk(wav, from, *b"cue ").filter(|cue| cue.len >= CUE_LEAST)?;
    let start = le_i32(wav, cue.start.checked_add(WAV_CUE_LOOPSTART_OFFSET)?)?;
    let length = find_chunk(wav, cue.next, *b"LIST")
        .filter(|list| list.len >= LIST_LEAST)
        .and_then(|list| {
            let mark = read_array(wav, list.start.checked_add(WAV_LIST_MARK_OFFSET)?)?;
            (mark == *b"mark")
                .then(|| le_i32(wav, list.start.checked_add(WAV_LIST_LENGTH_OFFSET)?))?
        });
    Some(Loop { start, length })
}

/// The values of one sample's bytes each, `N` bytes to a sample.
fn values<const N: usize, T>(data: &[u8], value: impl Fn([u8; N]) -> T) -> Vec<T> {
    data.as_chunks::<N>().0.iter().map(|b| value(*b)).collect()
}

/// A floating-point sample as a whole one.
#[expect(
    clippy::cast_possible_truncation,
    reason = "spec WAV-4.3: C's conversion of a value that is inside the range already"
)]
fn whole(sample: f64) -> i16 {
    (sample * FULL_SCALE)
        .trunc()
        .clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16
}

impl Recording {
    /// Reads the WAV file `wav` as FTEQW does.
    ///
    /// Implements WAV-4.
    ///
    /// # Errors
    ///
    /// What the file lacks, or has that FTEQW does not play.
    pub fn read(wav: &[u8]) -> Result<Self, RecordingError> {
        let riff = find_chunk(wav, 0, *b"RIFF")
            .filter(|riff| {
                read_array(wav, riff.start.saturating_add(WAV_CHUNK_HEADER_SIZE)) == Some(*b"WAVE")
            })
            .ok_or(RecordingError::MissingRiff)?;
        let inside = riff.start.saturating_add(RIFF_HEADER);
        let fmt = find_chunk(wav, inside, *b"fmt ")
            .filter(|fmt| fmt.len >= FMT_LEAST)
            .ok_or(RecordingError::MissingFmt)?;
        let field = |offset: usize| fmt.start.saturating_add(offset);
        let (Some(tag), Some(channels), Some(rate), Some(bits)) = (
            le_u16(wav, field(WAV_CHUNK_HEADER_SIZE)),
            le_u16(wav, field(FMT_CHANNELS)),
            le_i32(wav, field(FMT_RATE)),
            le_u16(wav, field(FMT_BITS)),
        ) else {
            return Err(RecordingError::MissingFmt);
        };
        let format = if tag == FORMAT_EXTENSIBLE
            && le_i16(wav, field(FMT_EXTENSION_SIZE)).is_some_and(|size| size >= EXTENSION_LEAST)
            && read_array(wav, field(FMT_SUBFORMAT).saturating_add(2)) == Some(SUBFORMAT_TAIL)
        {
            le_u16(wav, field(FMT_SUBFORMAT))
                .filter(|format| matches!(*format, FORMAT_PCM | FORMAT_FLOAT))
                .unwrap_or(tag)
        } else {
            tag
        };
        let channels = match channels {
            1 => Channels::One,
            2 => Channels::Two,
            _ => return Err(RecordingError::Channels),
        };
        let looped = read_loop(wav, inside);
        let data = find_chunk(wav, inside, *b"data").ok_or(RecordingError::MissingData)?;
        let rate = u32::try_from(rate)
            .ok()
            .filter(|rate| *rate > 0)
            .ok_or(RecordingError::Rate(rate))?;
        let width = usize::from(bits).div_ceil(BITS_IN_BYTE);
        let moment = width.saturating_mul(channels.count());
        let held = data
            .len
            .checked_div(moment)
            .ok_or(RecordingError::Width(bits))?;
        // A loop's length of 0 is none, and one past the data is the data's.
        let count = looped
            .as_ref()
            .and_then(|looped| usize::try_from(looped.start.checked_add(looped.length?)?).ok())
            .filter(|count| *count > 0)
            .map_or(held, |count| count.min(held));
        let start = data.start.saturating_add(WAV_CHUNK_HEADER_SIZE);
        let bytes = wav
            .get(start..start.saturating_add(count.saturating_mul(moment)))
            .unwrap_or_default();
        let samples = match (format, width) {
            (FORMAT_PCM, 1) if usize::from(bits) == BITS_IN_BYTE => Samples::Eight(
                bytes
                    .iter()
                    .map(|byte| i8::from_le_bytes([byte ^ BYTE_SIGN]))
                    .collect(),
            ),
            (FORMAT_PCM, TWO_BYTES) => Samples::Sixteen(values(bytes, i16::from_le_bytes)),
            // The lowest bytes are dropped.
            (FORMAT_PCM, THREE_BYTES) => Samples::Sixteen(values(bytes, |[_, low, high]| {
                i16::from_le_bytes([low, high])
            })),
            (FORMAT_PCM, FOUR_BYTES) => Samples::Sixteen(values(bytes, |[_, _, low, high]| {
                i16::from_le_bytes([low, high])
            })),
            (FORMAT_FLOAT, FOUR_BYTES) => Samples::Sixteen(values(bytes, |sample| {
                whole(f64::from(f32::from_le_bytes(sample)))
            })),
            (FORMAT_FLOAT, EIGHT_BYTES) => {
                Samples::Sixteen(values(bytes, |sample| whole(f64::from_le_bytes(sample))))
            }
            (FORMAT_PCM | FORMAT_FLOAT, _) => return Err(RecordingError::Width(bits)),
            _ => return Err(RecordingError::Format(format)),
        };
        Ok(Self {
            rate,
            channels,
            samples,
            loopstart: looped
                .and_then(|looped| usize::try_from(looped.start).ok())
                .map(|start| start.min(count)),
        })
    }
}

#[cfg(test)]
mod tests;

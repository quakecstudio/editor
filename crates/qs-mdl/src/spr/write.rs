// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake-Tools@c0d1b91c74eb654365ac7755bc837e497caaca73: qutils/SPRGEN/SPRGEN.C, WriteSprite, WriteFrame

//! Sprites written: [`Sprite::to_bytes`] lays a sprite out as id's sprgen `WriteSprite` does
//! (SPR-3), and [`Sprite::made`] sets its header from its frames as sprgen does. A sprite
//! written and read again is the same sprite.

#[cfg(test)]
mod tests;

use core::fmt;

use super::{
    SPR_HEADER_SIZE, SPR_MAGIC, SPR_SINGLE, SPR_VERSION, Sprite, SpriteFrame, SpriteFrameEntry,
    SpriteGroup, SpriteHeader,
};

/// Why a sprite could not be written: each is a sprite id's loader would refuse or misread.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SprWriteError {
    /// More frames than a 32-bit count holds (SPR-3.4).
    TooManyFrames {
        /// The frames given.
        count: usize,
    },
    /// A frame's pixels are not its width times its height, or its size is negative (SPR-3.4).
    FrameSize {
        /// The frame's width.
        width: i32,
        /// The frame's height.
        height: i32,
        /// The pixels given.
        pixels: usize,
    },
    /// A frame group has no frame (SPR-3.4).
    EmptyGroup,
    /// A frame group's intervals are not one to a frame (SPR-3.4).
    IntervalCount {
        /// The intervals given.
        intervals: usize,
        /// The frames given.
        frames: usize,
    },
    /// A frame group's interval, or a frame's time, is not greater than 0 (SPR-3.4).
    BadInterval {
        /// The interval given.
        interval: f32,
    },
    /// A frame group's type is `SPR_SINGLE`, which reads as one frame (SPR-3.4).
    GroupTypeSingle,
}

impl fmt::Display for SprWriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooManyFrames { count } => write!(f, "{count} frames are too many for a sprite"),
            Self::FrameSize {
                width,
                height,
                pixels,
            } => write!(
                f,
                "a frame of {width} by {height} pixels cannot have {pixels} pixels"
            ),
            Self::EmptyGroup => f.write_str("a frame group has no frame"),
            Self::IntervalCount { intervals, frames } => write!(
                f,
                "a frame group of {frames} frames has {intervals} intervals: one to a frame"
            ),
            Self::BadInterval { interval } => write!(
                f,
                "a frame's time of {interval} is not greater than 0 (`interval<=0`)"
            ),
            Self::GroupTypeSingle => {
                f.write_str("a frame group's type is SPR_SINGLE, which reads as one frame")
            }
        }
    }
}

impl core::error::Error for SprWriteError {}

impl<'a> Sprite<'a> {
    /// A sprite of `frames`, of type `sprite_type` and sync `sync_type`, its header set from
    /// its frames as id's sprgen `WriteSprite` sets it.
    ///
    /// Implements SPR-3.1: `width` and `height` are the largest of every frame's, groups'
    /// frames among them, and the bounding radius is the distance to a corner of a box half
    /// that size; the beam length is 0.
    ///
    /// # Errors
    ///
    /// [`SprWriteError::TooManyFrames`] when the frame entries do not fit a 32-bit count.
    pub fn made(
        sprite_type: i32,
        sync_type: i32,
        frames: Vec<SpriteFrameEntry<'a>>,
    ) -> Result<Self, SprWriteError> {
        let numframes = i32::try_from(frames.len()).map_err(|_| SprWriteError::TooManyFrames {
            count: frames.len(),
        })?;
        let (mut width, mut height) = (0, 0);
        for frame in frames.iter().flat_map(SpriteFrameEntry::frames) {
            width = frame.width.max(width);
            height = frame.height.max(height);
        }
        // sprgen's `sqrt (((framesmaxs[0] >> 1) * (framesmaxs[0] >> 1)) + ...)`, in a double
        // that holds every square of an `int` exactly.
        let (half_width, half_height) = (f64::from(width >> 1), f64::from(height >> 1));
        let radius = (half_width * half_width + half_height * half_height).sqrt();
        #[expect(
            clippy::cast_possible_truncation,
            reason = "spec SPR-3.1: sprgen stores the double in a float, rounding to nearest"
        )]
        let bounding_radius = radius as f32;
        Ok(Self {
            header: SpriteHeader {
                sprite_type,
                bounding_radius,
                width,
                height,
                numframes,
                beam_length: 0.0,
                sync_type,
            },
            frames,
        })
    }

    /// The sprite's file, laid out as id's sprgen `WriteSprite` and `WriteFrame` write it.
    ///
    /// Implements SPR-3.2 to SPR-3.4: the header as it is held, its `numframes` the entries'
    /// count, then each entry in order, its frame type, then its frame or its group.
    ///
    /// # Errors
    ///
    /// Any [`SprWriteError`]: each is a sprite id's loader would refuse or read otherwise.
    pub fn to_bytes(&self) -> Result<Vec<u8>, SprWriteError> {
        let count = self.frames.len();
        let numframes = i32::try_from(count).map_err(|_| SprWriteError::TooManyFrames { count })?;
        let header = &self.header;
        let mut out = Vec::with_capacity(SPR_HEADER_SIZE);
        out.extend_from_slice(&SPR_MAGIC);
        let int = |out: &mut Vec<u8>, value: i32| out.extend_from_slice(&value.to_le_bytes());
        let float = |out: &mut Vec<u8>, value: f32| out.extend_from_slice(&value.to_le_bytes());
        int(&mut out, SPR_VERSION);
        int(&mut out, header.sprite_type);
        float(&mut out, header.bounding_radius);
        int(&mut out, header.width);
        int(&mut out, header.height);
        int(&mut out, numframes);
        float(&mut out, header.beam_length);
        // id's shipped sprites and `Mod_LoadSpriteModel` hold the sync as an `int` (SPR-3.1).
        int(&mut out, header.sync_type);
        for entry in &self.frames {
            match entry {
                SpriteFrameEntry::Single(frame) => {
                    int(&mut out, SPR_SINGLE);
                    frame.write_to(&mut out)?;
                }
                SpriteFrameEntry::Group(group) => {
                    if group.frame_type == SPR_SINGLE {
                        return Err(SprWriteError::GroupTypeSingle);
                    }
                    let frames = group.frames.len();
                    if frames == 0 {
                        return Err(SprWriteError::EmptyGroup);
                    }
                    if group.intervals.len() != frames {
                        return Err(SprWriteError::IntervalCount {
                            intervals: group.intervals.len(),
                            frames,
                        });
                    }
                    let numframes = i32::try_from(frames)
                        .map_err(|_| SprWriteError::TooManyFrames { count: frames })?;
                    int(&mut out, group.frame_type);
                    int(&mut out, numframes);
                    for &interval in &group.intervals {
                        positive(interval)?;
                        float(&mut out, interval);
                    }
                    for frame in &group.frames {
                        frame.write_to(&mut out)?;
                    }
                }
            }
        }
        Ok(out)
    }
}

impl<'a> SpriteGroup<'a> {
    /// A frame group of type [`super::SPR_GROUP`] showing each of `frames` for its time in
    /// seconds, in turn.
    ///
    /// Implements SPR-3.3: each interval is the time its frame ends, the running sum of the
    /// times in a float, as sprgen's `totinterval` adds them.
    ///
    /// # Errors
    ///
    /// [`SprWriteError::EmptyGroup`] for no frame, and [`SprWriteError::BadInterval`] for a
    /// time not greater than 0, which sprgen refuses as `Non-positive interval`.
    pub fn timed(frames: Vec<(SpriteFrame<'a>, f32)>) -> Result<Self, SprWriteError> {
        if frames.is_empty() {
            return Err(SprWriteError::EmptyGroup);
        }
        let mut ends = 0.0_f32;
        let mut intervals = Vec::with_capacity(frames.len());
        let mut images = Vec::with_capacity(frames.len());
        for (frame, time) in frames {
            positive(time)?;
            ends += time;
            intervals.push(ends);
            images.push(frame);
        }
        Ok(Self {
            frame_type: super::SPR_GROUP,
            intervals,
            frames: images,
        })
    }
}

impl<'a> SpriteFrameEntry<'a> {
    /// Its frames: itself, or its group's.
    #[must_use]
    pub fn frames(&self) -> &[SpriteFrame<'a>] {
        match self {
            Self::Single(frame) => core::slice::from_ref(frame),
            Self::Group(group) => &group.frames,
        }
    }
}

/// `interval` when it is greater than 0, which `Mod_LoadSpriteGroup` requires (SPR-2.6); NaN
/// is refused, so a sprite written is one that loads.
fn positive(interval: f32) -> Result<(), SprWriteError> {
    if interval > 0.0 {
        Ok(())
    } else {
        Err(SprWriteError::BadInterval { interval })
    }
}

impl SpriteFrame<'_> {
    /// id's `WriteFrame`: the frame's origin, width and height, then its pixels, appended to
    /// `out` (SPR-2.2).
    fn write_to(&self, out: &mut Vec<u8>) -> Result<(), SprWriteError> {
        let bad = SprWriteError::FrameSize {
            width: self.width,
            height: self.height,
            pixels: self.pixels.len(),
        };
        let size = self.width.checked_mul(self.height).ok_or(bad)?;
        if self.width < 0
            || self.height < 0
            || usize::try_from(size).ok() != Some(self.pixels.len())
        {
            return Err(bad);
        }
        for value in [self.origin[0], self.origin[1], self.width, self.height] {
            out.extend_from_slice(&value.to_le_bytes());
        }
        out.extend_from_slice(self.pixels);
        Ok(())
    }
}

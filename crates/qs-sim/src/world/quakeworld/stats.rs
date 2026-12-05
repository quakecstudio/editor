// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_main.c, SV_Frame, SV_ReadPackets

//! QuakeWorld's server timing statistics, `svs.stats` (`docs/spec/quakeworld.md`, QW-23.1):
//! the wall time each frame took and the time between frames, and the packets read, latched
//! every hundred frames for `status` to print.

use core::time::Duration;
use std::time::Instant;

/// `STATFRAMES`, the frames whose times are latched together.
pub(crate) const STATFRAMES: i32 = 100;

/// `svstats_t`: the frames' times and packets since the last latch, and the last latched.
///
/// The times are the host's wall clock, `Sys_DoubleTime ()`, which the simulation never
/// reads: only `status` prints them.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct FrameStats {
    /// `active`, the time spent in the frames.
    active: Duration,
    /// `idle`, the time between them.
    idle: Duration,
    /// `count`, the frames since the last latch.
    count: i32,
    /// `packets`, the client packets read since the last latch.
    packets: i32,
    /// `latched_active`.
    pub(crate) latched_active: Duration,
    /// `latched_idle`.
    pub(crate) latched_idle: Duration,
    /// `latched_packets`.
    pub(crate) latched_packets: i32,
    /// `SV_Frame`'s `static double end`, when the last frame ended; `None` before the first,
    /// whose idle time is then none.
    end: Option<Instant>,
}

impl FrameStats {
    /// `start = Sys_DoubleTime (); svs.stats.idle += start - end;`: the frame starting now,
    /// returned for [`Self::end_frame`].
    pub(crate) fn begin_frame(&mut self) -> Instant {
        let start = Instant::now();
        if let Some(end) = self.end {
            self.idle = self
                .idle
                .saturating_add(start.saturating_duration_since(end));
        }
        start
    }

    /// `svs.stats.packets++;`, a client's packet read.
    pub(crate) fn count_packet(&mut self) {
        self.packets = self.packets.wrapping_add(1);
    }

    /// The frame that began at `start` ending now: its time added to `active`, and every
    /// [`STATFRAMES`] frames the counts latched and started again.
    pub(crate) fn end_frame(&mut self, start: Instant) {
        let end = Instant::now();
        self.end = Some(end);
        self.active = self
            .active
            .saturating_add(end.saturating_duration_since(start));
        self.count = self.count.wrapping_add(1);
        if self.count == STATFRAMES {
            self.latched_active = core::mem::take(&mut self.active);
            self.latched_idle = core::mem::take(&mut self.idle);
            self.latched_packets = core::mem::take(&mut self.packets);
            self.count = 0;
        }
    }
}

#[cfg(test)]
mod tests;

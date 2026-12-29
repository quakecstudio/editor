// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! The clocks a frame runs by.

/// The client's clocks.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Clock {
    /// `cl.time` and `cl.oldtime` (CLIENT-5.1).
    pub(super) time: f32,
    pub(super) old_time: f32,
    /// `cl.mtime`, the times of the last two messages, the latest first (CLIENT-1.4).
    pub(super) messages: [f32; 2],
    /// `host_frametime`, the host's frame, which the view's kicks, drift, lag and fades
    /// count (VIEW-3.2, VIEW-2.2, VIEW-3.5, VIEW-4.5).
    pub(super) frametime: f32,
    /// `realtime`, the host's clock, which an intermission with no server counts (H2-27.6).
    pub(super) realtime: f64,
}

impl Clock {
    /// `CL_ClearState`'s: the host's two clocks run on, and the level's start again.
    pub(super) fn cleared(self) -> Self {
        Self {
            frametime: self.frametime,
            realtime: self.realtime,
            ..Self::default()
        }
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/pr_cmds.c, PF_AdvanceFrame, PF_RewindFrame, PF_advanceweaponframe

//! Hexen II's frame stepping builtins (H2-4.19 to H2-4.21): `self`'s `frame` or `weaponframe`
//! moved one step through a range, and what the step did. Each compares and steps in floats,
//! as uHexen2 does.

/// What `AdvanceFrame` and `RewindFrame` return (H2-4.19, H2-4.20).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameCycle {
    /// 0: the frame was outside the range and is now its start, or stepped to a frame that is
    /// not the end.
    Stepped,
    /// 1: the frame was the end and is now the start.
    Wrapped,
    /// 2: the frame stepped onto the end.
    Ended,
}

impl FrameCycle {
    /// The float the builtin returns.
    #[must_use]
    pub const fn value(self) -> f32 {
        match self {
            Self::Stepped => 0.0,
            Self::Wrapped => 1.0,
            Self::Ended => 2.0,
        }
    }

    /// `PF_AdvanceFrame`'s step of `frame` from `start` up to `end` (H2-4.19): a frame below
    /// `start` or above `end` becomes `start`; the end wraps to `start`; any other frame goes
    /// up by one. Returns the new frame and the cycle.
    #[must_use]
    #[expect(
        clippy::float_cmp,
        reason = "spec H2-4.19: uHexen2 compares the frame to the end exactly"
    )]
    pub fn advance(frame: f32, start: f32, end: f32) -> (f32, Self) {
        if frame < start || frame > end {
            return (start, Self::Stepped);
        }
        if frame == end {
            return (start, Self::Wrapped);
        }
        let next = frame + 1.0;
        (
            next,
            if next == end {
                Self::Ended
            } else {
                Self::Stepped
            },
        )
    }

    /// `PF_RewindFrame`'s step of `frame` from `start` down to `end` (H2-4.20): a frame above
    /// `start` or below `end` becomes `start`; the end wraps to `start`; any other frame goes
    /// down by one.
    #[must_use]
    #[expect(
        clippy::float_cmp,
        reason = "spec H2-4.20: uHexen2 compares the frame to the end exactly"
    )]
    pub fn rewind(frame: f32, start: f32, end: f32) -> (f32, Self) {
        if frame > start || frame < end {
            return (start, Self::Stepped);
        }
        if frame == end {
            return (start, Self::Wrapped);
        }
        let next = frame - 1.0;
        (
            next,
            if next == end {
                Self::Ended
            } else {
                Self::Stepped
            },
        )
    }
}

/// `WF_NORMAL_ADVANCE` (H2-4.21).
const WF_NORMAL_ADVANCE: f32 = 0.0;
/// `WF_CYCLE_STARTED` (H2-4.21).
const WF_CYCLE_STARTED: f32 = 1.0;
/// `WF_CYCLE_WRAPPED` (H2-4.21).
const WF_CYCLE_WRAPPED: f32 = 2.0;
/// `WF_LAST_FRAME` (H2-4.21).
const WF_LAST_FRAME: f32 = 3.0;

/// What `advanceweaponframe` returns, `WF_NORMAL_ADVANCE` to `WF_LAST_FRAME` (H2-4.21).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeaponCycle {
    /// `WF_NORMAL_ADVANCE` 0: a step that did not reach the end frame.
    NormalAdvance,
    /// `WF_CYCLE_STARTED` 1: the frame was outside the range and is now the start frame.
    CycleStarted,
    /// `WF_CYCLE_WRAPPED` 2: the frame was the end frame and is now the start frame.
    CycleWrapped,
    /// `WF_LAST_FRAME` 3: the step reached the end frame.
    LastFrame,
}

impl WeaponCycle {
    /// The float the builtin returns.
    #[must_use]
    pub const fn value(self) -> f32 {
        match self {
            Self::NormalAdvance => WF_NORMAL_ADVANCE,
            Self::CycleStarted => WF_CYCLE_STARTED,
            Self::CycleWrapped => WF_CYCLE_WRAPPED,
            Self::LastFrame => WF_LAST_FRAME,
        }
    }

    /// `PF_advanceweaponframe`'s step of `frame` from `start` toward `end`, either way
    /// (H2-4.21): outside the range it becomes `start`; the end wraps to `start`; otherwise it
    /// moves one toward `end`, and not at all when the two are equal.
    #[must_use]
    #[expect(
        clippy::float_cmp,
        reason = "spec H2-4.21: uHexen2 compares the weapon frame to the end exactly"
    )]
    pub fn advance(frame: f32, start: f32, end: f32) -> (f32, Self) {
        let outside = (end > start && (frame > end || frame < start))
            || (end < start && (frame < end || frame > start));
        if outside {
            return (start, Self::CycleStarted);
        }
        if frame == end {
            return (start, Self::CycleWrapped);
        }
        let next = if start > end {
            frame - 1.0
        } else if start < end {
            frame + 1.0
        } else {
            frame
        };
        let cycle = if next == end {
            Self::LastFrame
        } else {
            Self::NormalAdvance
        };
        (next, cycle)
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_pred.c, CL_CalcClientTime

//! The server's clock as a client of FTE's server shows it (FTENET-11.10).

use qc_vm::convert::double_to_float;

/// The server's clock, as the client shows it.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct ServerClock {
    /// `cl.oldgametime`, `cl.gametime` and `cl.gametimemark`: the times of the last two messages,
    /// and when the latest one came.
    before: f32,
    latest: f32,
    arrived: f64,
    /// `realtime`.
    now: f64,
    /// `cl.servertime`.
    shown: f32,
}

/// How the clock goes from one message to the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::client) enum Pace {
    /// From the time before to the latest one, in as long as lies between them.
    Between,
    /// By itself, drawn to the latest message.
    Drifting,
}

impl ServerClock {
    /// `cl.servertime`.
    pub(super) const fn shown(self) -> f32 {
        self.shown
    }

    /// A frame begins, `frametime` seconds after the one before.
    pub(super) fn tick(&mut self, frametime: f32) {
        self.now += f64::from(frametime);
    }

    /// A message has come whose time is `time`.
    pub(super) const fn hear(&mut self, time: f32) {
        self.before = self.latest;
        self.latest = time;
        self.arrived = self.now;
    }

    /// `CL_CalcClientTime`: the time to show after `frametime` more seconds.
    pub(super) fn advance(&mut self, frametime: f32, pace: Pace) {
        const LONGEST: f32 = 0.1;
        let gap = self.latest - self.before;
        self.shown = match pace {
            Pace::Between => {
                let since = double_to_float(self.now - self.arrived);
                let part = if gap > 0.0 {
                    (since / gap.min(LONGEST)).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                self.before + part * gap
            }
            Pace::Drifting => self.drifted(frametime),
        };
    }

    /// With `cl_lerp_driftfrac` and `cl_lerp_driftbias` 0, as they are when FTE starts.
    fn drifted(&self, frametime: f32) -> f32 {
        const PULL: f32 = 0.02;
        const SLOW_PULL: f32 = 0.01;
        const FARTHEST: f32 = 0.5;
        const FAR: f32 = 0.3;
        if self.before == 0.0 || self.latest == 0.0 {
            return self.latest;
        }
        let time = self.shown + frametime;
        if time > self.latest {
            return self.latest;
        }
        if time > self.before {
            return (time - PULL * (self.latest - time)).max(self.shown);
        }
        if time < self.before - FARTHEST {
            self.before - FARTHEST
        } else if time < self.before - FAR {
            time + PULL * (self.before - time)
        } else {
            time + SLOW_PULL * (self.before - time)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Pace, ServerClock};

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.001
    }

    // spec FTENET-11.9: the clock goes from one message's time to the next in the time between them,
    // but no more than 0.1 seconds, and stands still then
    #[test]
    fn the_clock_goes_between_two_messages() {
        for (gap, after, shown) in [
            (0.0625, 0.0, 0.0),
            (0.0625, 0.031_25, 0.031_25),
            (0.0625, 1.0, 0.0625),
            (1.0, 0.05, 0.5),
            (1.0, 0.1, 1.0),
        ] {
            let mut clock = ServerClock::default();
            clock.hear(1.0);
            clock.hear(1.0 + gap);
            clock.tick(after);
            clock.advance(after, Pace::Between);
            assert!(near(clock.shown(), 1.0 + shown), "{gap} {after}: {clock:?}");
        }
        let mut clock = ServerClock::default();
        clock.hear(1.0);
        clock.hear(1.0);
        clock.advance(0.1, Pace::Between);
        assert!(near(clock.shown(), 1.0));
    }

    // spec FTENET-11.10: a clock that goes by itself is drawn to the times of the messages, never
    // goes back between them, and is no later than the latest
    #[test]
    fn a_drifting_clock_stays_near_the_messages() {
        let mut clock = ServerClock::default();
        let mut last = 0.0;
        for step in 1..200_u8 {
            let time = f32::from(step) * 0.0625;
            clock.hear(time);
            for _ in 0..4 {
                clock.advance(0.015_625, Pace::Drifting);
                assert!(clock.shown() >= last, "{} after {last}", clock.shown());
                assert!(clock.shown() <= time);
                last = clock.shown();
            }
            assert!(time - clock.shown() < 0.125, "{} at {time}", clock.shown());
        }
    }

    // spec FTENET-11.10: a clock that is behind is no more than half a second before the message
    // before the latest one
    #[test]
    fn a_drifting_clock_catches_up() {
        let after = |shown: f32| {
            let mut clock = ServerClock {
                shown,
                ..ServerClock::default()
            };
            clock.hear(10.0);
            clock.hear(10.1);
            clock.advance(0.0, Pace::Drifting);
            clock.shown()
        };
        assert!(near(after(5.0), 9.5));
        assert!(near(after(9.6), 9.608));
        assert!(near(after(9.8), 9.802));
        assert!(near(after(10.05), 10.05));
        assert!(near(after(20.0), 10.1));
        // The first message is where it starts.
        let mut clock = ServerClock::default();
        clock.hear(3.0);
        clock.advance(0.1, Pace::Drifting);
        assert!(near(clock.shown(), 3.0));
    }
}

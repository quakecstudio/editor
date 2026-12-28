// SPDX-License-Identifier: GPL-3.0-or-later

//! `--benchmark`: how long the window's frames take while the view turns slowly round the start.

use std::io::Write as _;
use std::time::{Duration, Instant};

/// A benchmark that runs.
pub(super) struct Benchmark {
    /// The seconds it runs.
    limit: f32,
    /// The frames drawn so far.
    frames: u32,
    /// The longest frame so far, in seconds.
    slowest: f32,
    /// The seconds the frames' work on the CPU took so far: the simulation, the relighting
    /// and the paint callback's recording, without the wait for the display.
    worked: f32,
    /// The longest such work, in seconds.
    longest_work: f32,
}

impl Benchmark {
    /// A benchmark of `limit` seconds.
    pub(super) const fn new(limit: f32) -> Self {
        Self {
            limit,
            frames: 0,
            slowest: 0.0,
            worked: 0.0,
            longest_work: 0.0,
        }
    }

    /// Counts a frame that came `frame` seconds after the last. The clock of a benchmark that
    /// `started` then starts at its first frame, `now`: the window's own appearance is not the
    /// renderer's.
    pub(super) fn count(&mut self, frame: f32, now: Instant, started: &mut Instant) {
        if self.frames == 0 {
            *started = now;
        } else {
            self.slowest = self.slowest.max(frame);
        }
        self.frames = self.frames.saturating_add(1);
    }

    /// Adds the `work` of the frame at `time` after the start. When the benchmark is over, prints
    /// its result for the level `map`; whether it is.
    pub(super) fn is_over(&mut self, work: Duration, time: Duration, map: &str) -> bool {
        let work = work.as_secs_f32();
        self.worked += work;
        self.longest_work = self.longest_work.max(work);
        let elapsed = time.as_secs_f32();
        let over = elapsed >= self.limit && self.frames > 1;
        if over {
            let counted = self.frames.saturating_sub(1);
            let frames = f64::from(counted);
            let mut out = std::io::stdout().lock();
            writeln!(
                out,
                "benchmark: {map} {:.0} fps average over {counted} frames in {elapsed:.1} s, slowest \
                 frame {:.1} ms, work per frame {:.2} ms average and {:.2} ms longest",
                frames / f64::from(elapsed),
                self.slowest * 1000.0,
                f64::from(self.worked) / frames * 1000.0,
                self.longest_work * 1000.0
            )
            .ok();
        }
        over
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1996-2001 Id Software, Inc.
// Copyright (C) 2002-2009 John Fitzgibbons and others
// Copyright (C) 2007-2008 Kristian Duske
// Copyright (C) 2010-2014 QuakeSpasm developers
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/host.c, Host_FilterTime
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/host.c, Host_FilterTime, Max_Fps_f
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/host.c, Host_FilterTime, _Host_Frame

//! The host's clock (`docs/spec/engine/client.md`, CLIENT-11): when a frame runs and how long
//! it is, by id's `Host_FilterTime` in GLQuake's look, QuakeSpasm's in its own and uHexen2's
//! in its, with uHexen2's `sys_adaptive` slices.
//!
//! Implements CLIENT-11.1, CLIENT-11.2, H2-28.7.

use qs_render::Look;

/// id's "`1.0/72.0`": no frame comes sooner (CLIENT-11.1).
const ID_MAXFPS: f64 = 72.0;
/// "`// don't allow really long or short frames`": 0.001 to 0.1 seconds (CLIENT-11.1).
const FRAMETIME_BOUNDS: (f64, f64) = (0.001, 0.1);
/// "`maxfps = CLAMP (10.f, host_maxfps.value, 1000.f);`" (CLIENT-11.2).
const MAXFPS_BOUNDS: (f32, f32) = (10.0, 1000.0);
/// `Max_Fps_f`'s "`if (var->value > 72)`" (CLIENT-11.2).
const MAXFPS_PHYSICS: f32 = 72.0;
/// `host_maxfps`'s default, "`{"host_maxfps", "72", CVAR_ARCHIVE}`" (CLIENT-11.2).
const DEFAULT_MAXFPS: f32 = 72.0;
/// uHexen2's slice of a long frame, "`if (host_frametime > 0.05) host_frametime = 0.05;`", and
/// its frame length past which only one slice runs, "`if (total_host_frametime > 1.0)
/// total_host_frametime = 0.05;`" (H2-28.7).
const UHEXEN2_SLICE: f64 = 0.05;
const UHEXEN2_LONGEST: f64 = 1.0;
/// `Max_Fps_f`'s warning, which `Con_Warning` prints after "`Warning: `" (CLIENT-11.2).
const MAXFPS_WARNING: &str = "\x02Warning: host_maxfps above 72 breaks physics.";

/// The settings `Host_FilterTime` reads (CLIENT-11.1, CLIENT-11.2).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ClockSettings {
    /// `host_framerate`.
    pub(crate) framerate: f32,
    /// QuakeSpasm's `host_maxfps`.
    pub(crate) maxfps: f32,
    /// QuakeSpasm's `host_timescale`.
    pub(crate) timescale: f32,
}

impl ClockSettings {
    /// The settings `setting` gives by name, one it lacks 0.
    pub(crate) fn read(setting: impl Fn(&str) -> Option<f32>) -> Self {
        let setting = |name: &str| setting(name).unwrap_or(0.0);
        Self {
            framerate: setting("host_framerate"),
            maxfps: setting("host_maxfps"),
            timescale: setting("host_timescale"),
        }
    }

    /// QuakeSpasm's `SCR_SetUpToDrawConsole`'s "`timescale = (host_timescale.value > 0) ?
    /// host_timescale.value : 1;`" in `look`; GLQuake's and uHexen2's have none (REND-13.13).
    pub(crate) fn console_timescale(self, look: Look) -> f32 {
        match look {
            Look::QuakeSpasm if self.timescale > 0.0 => self.timescale,
            Look::QuakeSpasm | Look::GlQuake | Look::Hexen2 => 1.0,
        }
    }
}

/// Whether frames wait for their time, `cls.timedemo` (CLIENT-11.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FramePace {
    /// No frame comes sooner than the host's rate allows.
    Limited,
    /// A `timedemo` plays: every frame runs.
    Unlimited,
}

/// `realtime` and `oldrealtime`, and the `host_maxfps` last seen, for `Max_Fps_f`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct HostClock {
    realtime: f64,
    oldrealtime: f64,
    maxfps: f32,
}

impl Default for HostClock {
    fn default() -> Self {
        Self {
            realtime: 0.0,
            oldrealtime: 0.0,
            maxfps: DEFAULT_MAXFPS,
        }
    }
}

impl HostClock {
    /// `Host_FilterTime (time)` in `look` (CLIENT-11.1, CLIENT-11.2): the frame's
    /// `host_frametime`, or none when it is too soon to run one.
    pub(crate) fn filter(
        &mut self,
        time: f32,
        look: Look,
        settings: ClockSettings,
        pace: FramePace,
    ) -> Option<f64> {
        self.realtime += f64::from(time);
        let maxfps = match look {
            Look::GlQuake | Look::Hexen2 => ID_MAXFPS,
            Look::QuakeSpasm => {
                let (low, high) = MAXFPS_BOUNDS;
                f64::from(clamp(low, settings.maxfps, high))
            }
        };
        if pace == FramePace::Limited && self.realtime - self.oldrealtime < 1.0 / maxfps {
            return None;
        }
        let frametime = self.realtime - self.oldrealtime;
        self.oldrealtime = self.realtime;
        let (low, high) = FRAMETIME_BOUNDS;
        Some(match look {
            Look::QuakeSpasm if settings.timescale > 0.0 => {
                frametime * f64::from(settings.timescale)
            }
            Look::QuakeSpasm | Look::GlQuake | Look::Hexen2 if settings.framerate > 0.0 => {
                f64::from(settings.framerate)
            }
            Look::QuakeSpasm => clamp(low, frametime, high),
            // id's two tests, "`if (host_frametime > 0.1)`" then "`< 0.001`".
            Look::GlQuake => frametime.min(high).max(low),
            // H2-28.7: "`if (host_frametime > 0.05 && !sys_adaptive.integer)`", `sys_adaptive`
            // "1", so a long frame is sliced instead ([`HostClock::adaptive`]).
            Look::Hexen2 => frametime.max(low),
        })
    }

    /// uHexen2's `sys_adaptive` loop over a host frame of `frametime` in `look` (H2-28.7): the
    /// server frames it runs, each "`if (host_frametime > 0.05) host_frametime = 0.05;`", one
    /// alone past a second, until less than a slice is left, which goes back to the next
    /// frame, "`oldrealtime -= total_host_frametime;`"; and the host's frame time after them,
    /// less that. Other looks run one server frame of the whole.
    pub(crate) fn adaptive(&mut self, look: Look, frametime: f64) -> (Vec<f64>, f64) {
        match look {
            Look::QuakeSpasm | Look::GlQuake => (vec![frametime], frametime),
            Look::Hexen2 => {
                let slice = frametime.min(UHEXEN2_SLICE);
                let mut total = if frametime > UHEXEN2_LONGEST {
                    UHEXEN2_SLICE
                } else {
                    frametime
                };
                let (mut slices, mut host_frametime) = (Vec::new(), frametime);
                loop {
                    slices.push(slice);
                    total -= UHEXEN2_SLICE;
                    if total > 0.0 && total < UHEXEN2_SLICE {
                        host_frametime -= total;
                        self.oldrealtime -= total;
                        break;
                    }
                    // "`} while (total_host_frametime > 0);`"
                    if total > 0.0 {
                        continue;
                    }
                    break;
                }
                (slices, host_frametime)
            }
        }
    }

    /// The host's clock starts again from now: a level's load is no frame's time.
    pub(crate) const fn restart(&mut self) {
        self.oldrealtime = self.realtime;
    }

    /// `Max_Fps_f`'s warning when `host_maxfps` changed to above 72 since last asked, in
    /// QuakeSpasm's look, which has the setting (CLIENT-11.2).
    pub(crate) fn maxfps_warning(&mut self, look: Look, maxfps: f32) -> Option<&'static str> {
        let changed = maxfps.to_bits() != self.maxfps.to_bits();
        self.maxfps = maxfps;
        let has_setting = match look {
            Look::QuakeSpasm => true,
            Look::GlQuake | Look::Hexen2 => false,
        };
        (has_setting && changed && maxfps > MAXFPS_PHYSICS).then_some(MAXFPS_WARNING)
    }
}

/// `CLAMP (minval, val, maxval)`: "`(x_ < valmin_) ? valmin_ : (x_ > valmax_) ? valmax_ :
/// x_`".
fn clamp<T: PartialOrd>(min: T, value: T, max: T) -> T {
    if value < min {
        min
    } else if value > max {
        max
    } else {
        value
    }
}

#[cfg(test)]
mod tests;

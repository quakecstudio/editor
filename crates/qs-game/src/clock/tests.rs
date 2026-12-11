// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use qs_render::Look;

use super::{ClockSettings, FramePace, HostClock};

/// The settings as each engine ships them: `host_framerate` 0, `host_maxfps` 72,
/// `host_timescale` 0.
const DEFAULTS: ClockSettings = ClockSettings {
    framerate: 0.0,
    maxfps: 72.0,
    timescale: 0.0,
};

/// `time` seconds of the window in `look`, at the defaults but `settings`.
fn after(clock: &mut HostClock, time: f32, look: Look, settings: ClockSettings) -> Option<f64> {
    clock.filter(time, look, settings, FramePace::Limited)
}

// spec CLIENT-11.1: id's host runs a frame once 1/72 of a second has passed, of the time
// passed held to 0.001 to 0.1, or host_framerate when that is above 0
// spec CLIENT-11.3: a timedemo runs every frame, however soon
#[test]
fn ids_clock_runs_at_72_frames_a_second() {
    let mut clock = HostClock::default();
    assert_eq!(after(&mut clock, 0.01, Look::GlQuake, DEFAULTS), None);
    let frame = after(&mut clock, 0.005, Look::GlQuake, DEFAULTS).unwrap();
    assert!((frame - 0.015).abs() < 1e-6, "{frame}");
    assert_eq!(after(&mut clock, 0.5, Look::GlQuake, DEFAULTS), Some(0.1));
    // A timedemo's frame of a millisecond's tenth is held to 0.001.
    let short = clock.filter(0.0001, Look::GlQuake, DEFAULTS, FramePace::Unlimited);
    assert_eq!(short, Some(0.001));
    let fixed = ClockSettings {
        framerate: 0.25,
        ..DEFAULTS
    };
    assert_eq!(after(&mut clock, 0.02, Look::GlQuake, fixed), Some(0.25));
    // GLQuake has no host_maxfps nor host_timescale.
    let quakespasms = ClockSettings {
        maxfps: 10.0,
        timescale: 2.0,
        ..DEFAULTS
    };
    let frame = after(&mut clock, 0.02, Look::GlQuake, quakespasms).unwrap();
    assert!((frame - 0.02).abs() < 1e-6, "{frame}");
}

// spec CLIENT-11.2: QuakeSpasm's host runs a frame at host_maxfps held to 10 to 1000, scales
// it by host_timescale above 0 unbounded, else takes host_framerate, else holds it to 0.001 to
// 0.1
#[test]
fn quakespasms_clock_reads_maxfps_and_timescale() {
    let mut clock = HostClock::default();
    let at = |maxfps: f32| ClockSettings { maxfps, ..DEFAULTS };
    // 200 frames a second: 0.004 is too soon, 0.006 is not.
    assert_eq!(after(&mut clock, 0.004, Look::QuakeSpasm, at(200.0)), None);
    assert!(after(&mut clock, 0.002, Look::QuakeSpasm, at(200.0)).is_some());
    // 5 is held to 10: 0.09 is too soon.
    assert_eq!(after(&mut clock, 0.09, Look::QuakeSpasm, at(5.0)), None);
    assert!(after(&mut clock, 0.02, Look::QuakeSpasm, at(5.0)).is_some());
    // 5000 is held to 1000.
    assert_eq!(
        after(&mut clock, 0.0005, Look::QuakeSpasm, at(5000.0)),
        None
    );
    let slow = ClockSettings {
        timescale: 0.5,
        framerate: 0.25,
        ..DEFAULTS
    };
    let frame = after(&mut clock, 0.0195, Look::QuakeSpasm, slow).unwrap();
    assert!((frame - 0.01).abs() < 1e-6, "half the 0.02 passed: {frame}");
    let fast = ClockSettings {
        timescale: 10.0,
        ..DEFAULTS
    };
    let frame = after(&mut clock, 0.5, Look::QuakeSpasm, fast).unwrap();
    assert!((frame - 5.0).abs() < 1e-5, "not held to 0.1: {frame}");
    let fixed = ClockSettings {
        framerate: 0.25,
        ..DEFAULTS
    };
    assert_eq!(after(&mut clock, 0.02, Look::QuakeSpasm, fixed), Some(0.25));
    assert_eq!(
        after(&mut clock, 0.5, Look::QuakeSpasm, DEFAULTS),
        Some(0.1)
    );
}

// spec CLIENT-11.2: QuakeSpasm warns when host_maxfps changes to above 72, once a change;
// GLQuake has no such setting
#[test]
fn a_maxfps_above_72_warns_once() {
    let mut clock = HostClock::default();
    assert_eq!(clock.maxfps_warning(Look::QuakeSpasm, 72.0), None);
    let warned = clock.maxfps_warning(Look::QuakeSpasm, 144.0);
    assert_eq!(
        warned,
        Some("\x02Warning: host_maxfps above 72 breaks physics.")
    );
    assert_eq!(
        clock.maxfps_warning(Look::QuakeSpasm, 144.0),
        None,
        "unchanged"
    );
    assert_eq!(clock.maxfps_warning(Look::QuakeSpasm, 60.0), None);
    assert!(clock.maxfps_warning(Look::QuakeSpasm, 73.0).is_some());
    assert_eq!(clock.maxfps_warning(Look::GlQuake, 200.0), None);
}

// spec REND-13.13: the console slides by the time the frame took, its host_timescale above 0
// taken out, in QuakeSpasm's look only
#[test]
fn the_consoles_timescale() {
    let scaled = ClockSettings {
        timescale: 0.25,
        ..DEFAULTS
    };
    assert_eq!(scaled.console_timescale(Look::QuakeSpasm), 0.25);
    assert_eq!(scaled.console_timescale(Look::GlQuake), 1.0);
    let below = ClockSettings {
        timescale: -1.0,
        ..DEFAULTS
    };
    assert_eq!(below.console_timescale(Look::QuakeSpasm), 1.0);
}

// spec CLIENT-11.1: a restart starts the next frame's time from now
#[test]
fn a_restart_drops_the_time_passed() {
    let mut clock = HostClock::default();
    assert_eq!(after(&mut clock, 0.01, Look::GlQuake, DEFAULTS), None);
    clock.restart();
    assert_eq!(after(&mut clock, 0.01, Look::GlQuake, DEFAULTS), None);
    assert!(after(&mut clock, 0.01, Look::GlQuake, DEFAULTS).is_some());
}

// spec H2-28.7: uHexen2's host runs a frame once 1/72 of a second has passed, at least 0.001
// long and, with sys_adaptive, not held to 0.05; host_framerate replaces it; there is no
// host_maxfps nor host_timescale
#[test]
fn uhexen2s_clock_holds_no_long_frame() {
    let mut clock = HostClock::default();
    assert_eq!(after(&mut clock, 0.01, Look::Hexen2, DEFAULTS), None);
    let frame = after(&mut clock, 0.005, Look::Hexen2, DEFAULTS).unwrap();
    assert!((frame - 0.015).abs() < 1e-6, "{frame}");
    assert_eq!(after(&mut clock, 0.5, Look::Hexen2, DEFAULTS), Some(0.5));
    let short = clock.filter(0.0001, Look::Hexen2, DEFAULTS, FramePace::Unlimited);
    assert_eq!(short, Some(0.001));
    let settings = ClockSettings {
        framerate: 0.25,
        maxfps: 500.0,
        timescale: 2.0,
    };
    assert_eq!(after(&mut clock, 1.0 / 144.0, Look::Hexen2, settings), None);
    assert_eq!(
        after(&mut clock, 1.0 / 72.0, Look::Hexen2, settings),
        Some(0.25)
    );
    assert_eq!(settings.console_timescale(Look::Hexen2), 1.0);
    assert_eq!(clock.maxfps_warning(Look::Hexen2, 500.0), None);
}

// spec H2-28.7: uHexen2 runs a long frame's server in slices of at most 0.05, one alone past a
// second; under a slice left goes back to the next frame
#[test]
fn uhexen2_slices_a_long_frame() {
    let mut clock = HostClock::default();
    let (slices, frametime) = clock.adaptive(Look::Hexen2, 0.03);
    assert_eq!((slices, frametime), (vec![0.03], 0.03));
    let (slices, frametime) = clock.adaptive(Look::Hexen2, 0.05);
    assert_eq!((slices, frametime), (vec![0.05], 0.05));
    let (slices, frametime) = clock.adaptive(Look::Hexen2, 0.12);
    assert_eq!(slices, vec![0.05, 0.05]);
    assert!((frametime - 0.1).abs() < 1e-9, "{frametime}");
    // The 0.02 left is the next frame's: a frame comes 1/72 after the time handed back.
    let next = after(&mut clock, 0.0, Look::Hexen2, DEFAULTS).unwrap();
    assert!((next - 0.02).abs() < 1e-6, "{next}");
    let (slices, frametime) = clock.adaptive(Look::Hexen2, 2.0);
    assert_eq!((slices, frametime), (vec![0.05], 2.0));
    let (slices, frametime) = clock.adaptive(Look::Hexen2, f64::NAN);
    assert_eq!(slices.len(), 1);
    assert!(frametime.is_nan());
    let (slices, frametime) = clock.adaptive(Look::QuakeSpasm, 0.12);
    assert_eq!((slices, frametime), (vec![0.12], 0.12));
}

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1996-2001 Id Software, Inc.
// Copyright (C) 2002-2009 John Fitzgibbons and others
// Copyright (C) 2007-2008 Kristian Duske
// Copyright (C) 2010-2014 QuakeSpasm developers
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/gl_screen.c, SCR_DrawRam, SCR_DrawTurtle, SCR_DrawNet, SCR_DrawPause, SCR_DrawLoading, SCR_BeginLoadingPlaque
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/gl_screen.c, SCR_DrawNet, SCR_DrawFPS
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/gl_screen.c, SCR_DrawFPS, SCR_DrawClock, SCR_DrawDevStats

//! The screen's settings and its small pictures (`docs/spec/engine/view.md`, VIEW-7): the
//! `screen.c` and `console.c` settings the client reads each frame, and the turtle, the net,
//! the pause and QuakeWorld's frame rate `SCR_UpdateScreen` draws over the view.
//!
//! Implements VIEW-7.

use crate::devstats::DevStats;
use crate::hud::Layout;

/// `scr_conspeed`'s default, "300" (VIEW-7.1).
const DEFAULT_CONSPEED: f32 = 300.0;
/// `scr_centertime`'s default, "2" (VIEW-7.1).
const DEFAULT_CENTERTIME: f32 = 2.0;
/// `scr_printspeed`'s default, "8" (VIEW-7.1).
const DEFAULT_PRINTSPEED: f32 = 8.0;
/// `con_notifytime`'s default, "3" (VIEW-7.1).
const DEFAULT_NOTIFYTIME: f32 = 3.0;
/// `SCR_DrawTurtle`: "`if (host_frametime < 0.1)`" (VIEW-7.3).
const TURTLE_FRAMETIME: f32 = 0.1;
/// `SCR_DrawTurtle`: "`if (count < 3) return;`" (VIEW-7.3).
const TURTLE_FRAMES: i32 = 3;
/// Quake's `SCR_DrawNet`: "`if (realtime - cl.last_received_message < 0.3)`" (VIEW-7.4).
const NET_SILENCE: f64 = 0.3;
/// QuakeWorld's `SCR_DrawNet`: "`< UPDATE_BACKUP-1`" (VIEW-7.4).
const NET_BACKLOG: u32 = 63;
/// QuakeWorld's `SCR_DrawFPS`: "`if ((t - lastframetime) >= 1.0)`" (VIEW-7.5).
const FPS_PERIOD: f64 = 1.0;
/// QuakeSpasm's `SCR_DrawFPS`: "`// update value every 3/4 second`", "`if (elapsed_time >
/// 0.75)`" (VIEW-7.8).
const RATE_PERIOD: f64 = 0.75;
/// QuakeSpasm's `SCR_DrawClock`: "`minutes = cl.time / 60;`" (VIEW-7.8).
const SECONDS_A_MINUTE: i32 = 60;

/// The `screen.c` and `console.c` settings the client reads each frame (VIEW-7.1), each a
/// cvar's value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenSettings {
    /// `scr_conspeed`: how fast the console slides, in lines a second (CON-3.1).
    pub conspeed: f32,
    /// `scr_centertime`: how long a centre print shows (HUD-3.1).
    pub centertime: f32,
    /// `scr_printspeed`: the finale's characters a second (HUD-3.3).
    pub printspeed: f32,
    /// `con_notifytime`: how long a notify line shows (CON-2.2).
    pub notifytime: f32,
    /// `showram`, whose picture GLQuake never draws (VIEW-7.2).
    pub showram: f32,
    /// `showturtle` (VIEW-7.3).
    pub showturtle: f32,
    /// `showpause` (VIEW-7.6).
    pub showpause: f32,
    /// QuakeWorld's `show_fps` (VIEW-7.5).
    pub show_fps: f32,
    /// QuakeSpasm's `scr_showfps` (VIEW-7.8).
    pub showfps: f32,
    /// QuakeSpasm's `scr_clock` (VIEW-7.8).
    pub clock: f32,
    /// QuakeSpasm's `devstats` (VIEW-7.9).
    pub devstats: f32,
    /// `developer`, which lets QuakeSpasm's `Con_DWarning` print (VIEW-7.13).
    pub developer: f32,
}

impl ScreenSettings {
    /// The settings `setting` gives by name (VIEW-7.1).
    pub fn read(setting: impl Fn(&str) -> f32) -> Self {
        Self {
            conspeed: setting("scr_conspeed"),
            centertime: setting("scr_centertime"),
            printspeed: setting("scr_printspeed"),
            notifytime: setting("con_notifytime"),
            showram: setting("showram"),
            showturtle: setting("showturtle"),
            showpause: setting("showpause"),
            show_fps: setting("show_fps"),
            showfps: setting("scr_showfps"),
            clock: setting("scr_clock"),
            devstats: setting("devstats"),
            developer: setting("developer"),
        }
    }
}

impl Default for ScreenSettings {
    fn default() -> Self {
        Self {
            conspeed: DEFAULT_CONSPEED,
            centertime: DEFAULT_CENTERTIME,
            printspeed: DEFAULT_PRINTSPEED,
            notifytime: DEFAULT_NOTIFYTIME,
            showram: 1.0,
            showturtle: 0.0,
            showpause: 1.0,
            show_fps: 0.0,
            showfps: 0.0,
            clock: 0.0,
            devstats: 0.0,
            developer: 0.0,
        }
    }
}

/// A picture `SCR_UpdateScreen` draws over the view (VIEW-7), in its order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScreenPic {
    /// `SCR_DrawNet`'s `net` at `(scr_vrect.x+64, scr_vrect.y)`.
    Net,
    /// QuakeWorld's `SCR_DrawFPS`: "`%3d FPS`" at the right, above the bar.
    Fps(i32),
    /// `SCR_DrawTurtle`'s `turtle` at `(scr_vrect.x, scr_vrect.y)`.
    Turtle,
    /// `SCR_DrawPause`'s `gfx/pause.lmp`, centred above the bar.
    Pause,
    /// `SCR_DrawLoading`'s `gfx/loading.lmp`, where the pause is drawn (VIEW-7.7).
    Loading,
    /// QuakeSpasm's `SCR_DrawFPS`, after the bar: "`%4.0f fps`" at the bottom right of its
    /// corner canvas, a line up from a clock (VIEW-7.8).
    FrameRate(f64, Row),
    /// QuakeSpasm's `SCR_DrawClock`, after the rate: "`%i:%i%i`", the minutes and the
    /// seconds of `cl.time` (VIEW-7.8).
    Clock(i32, i32),
    /// QuakeSpasm's `SCR_DrawDevStats`, after the bar and before the rate: each count and its
    /// peak on a dark box at the bottom left (VIEW-7.9).
    DevStats(DevStats),
}

/// The line QuakeSpasm's frame rate is drawn on (VIEW-7.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    /// The corner canvas's last, "`y = 200 - 8;`".
    Bottom,
    /// The one above it, "`if (scr_clock.value) y -= 8; //make room for clock`".
    AboveClock,
}

/// `scr_drawloading`: whether the next screen is the loading plaque's (VIEW-7.7).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Plaque {
    /// The ordinary screen.
    #[default]
    Hidden,
    /// `SCR_BeginLoadingPlaque` asked for one screen with the plaque.
    Shown,
}

/// How the client tells the connection is behind, for `SCR_DrawNet` (VIEW-7.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Link {
    /// Quake's: no message for 0.3 seconds.
    Quake,
    /// QuakeWorld's: the sequences sent and not acknowledged.
    QuakeWorld {
        /// `cls.netchan.outgoing_sequence - cls.netchan.incoming_acknowledged`.
        unacknowledged: u32,
    },
}

/// What one screen update reads of the client besides its settings (VIEW-7).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ScreenFrame {
    /// `host_frametime`.
    pub(crate) frametime: f32,
    /// How the connection is judged.
    pub(crate) link: Link,
    /// `cls.demoplayback`.
    pub(crate) source: Source,
    /// `cl.paused`.
    pub(crate) pause: Pause,
    /// The host's 2D layout: QuakeSpasm's draws its rate and clock.
    pub(crate) layout: Layout,
    /// `cl.time`.
    pub(crate) time: f64,
    /// `dev_stats` and `dev_peakstats` (VIEW-7.10).
    pub(crate) dev: DevStats,
}

/// Where the client's messages come from, `cls.demoplayback`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    /// A server.
    Server,
    /// A demo playing.
    Demo,
}

/// `cl.paused`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pause {
    /// The game runs.
    Running,
    /// The server paused it.
    Paused,
}

/// The screen's own state across frames: `SCR_DrawTurtle`'s and `SCR_DrawFPS`'s statics,
/// `realtime` and `cl.last_received_message` (VIEW-7).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct ScreenState {
    /// `realtime`, the host's clock.
    realtime: f64,
    /// `cl.last_received_message`.
    last_received_message: f64,
    /// `SCR_DrawTurtle`'s `static int count`.
    turtle_count: i32,
    /// `fps_count`, the frames since the rate was last taken.
    fps_count: i32,
    /// `SCR_DrawFPS`'s `static double lastframetime`.
    fps_time: f64,
    /// `SCR_DrawFPS`'s `static lastfps`.
    last_fps: i32,
    /// QuakeSpasm's `r_framecount`, each view drawn.
    frames: i64,
    /// QuakeSpasm's `SCR_DrawFPS`'s `static double oldtime`.
    rate_time: f64,
    /// Its `static int oldframecount`.
    rate_frames: i64,
    /// Its `static double lastfps`.
    rate: f64,
}

impl ScreenState {
    /// `Host_FilterTime`'s "`realtime += time;`".
    pub(crate) fn advance(&mut self, frametime: f32) {
        self.realtime += f64::from(frametime);
    }

    /// `CL_ReadFromServer`'s "`cl.last_received_message = realtime;`" for a message read.
    pub(crate) const fn received(&mut self) {
        self.last_received_message = self.realtime;
    }

    /// The pictures `SCR_UpdateScreen`'s ordinary branch draws, in its order (VIEW-7.2 to
    /// VIEW-7.6): `SCR_DrawRam`, `SCR_DrawNet`, QuakeWorld's `SCR_DrawFPS`, `SCR_DrawTurtle`
    /// and `SCR_DrawPause`, keeping the turtle's and the rate's counts as they do.
    pub(crate) fn pics(&mut self, settings: &ScreenSettings, frame: ScreenFrame) -> Vec<ScreenPic> {
        let mut out = Vec::new();
        // VIEW-7.2: `SCR_DrawRam` needs `r_cache_thrash`, which GLQuake only sets false.
        let behind = match frame.link {
            Link::Quake => self.realtime - self.last_received_message >= NET_SILENCE,
            Link::QuakeWorld { unacknowledged } => unacknowledged >= NET_BACKLOG,
        };
        if behind && frame.source == Source::Server {
            out.push(ScreenPic::Net);
        }
        let quake_world = match frame.link {
            Link::QuakeWorld { .. } => true,
            Link::Quake => false,
        };
        if quake_world && settings.show_fps != 0.0 {
            if self.realtime - self.fps_time >= FPS_PERIOD {
                self.last_fps = self.fps_count;
                self.fps_count = 0;
                self.fps_time = self.realtime;
            }
            out.push(ScreenPic::Fps(self.last_fps));
        }
        if settings.showturtle != 0.0 {
            if frame.frametime < TURTLE_FRAMETIME {
                self.turtle_count = 0;
            } else {
                self.turtle_count = self.turtle_count.saturating_add(1);
                if self.turtle_count >= TURTLE_FRAMES {
                    out.push(ScreenPic::Turtle);
                }
            }
        }
        if settings.showpause != 0.0 && frame.pause == Pause::Paused {
            out.push(ScreenPic::Pause);
        }
        if frame.layout == Layout::QuakeSpasm {
            // VIEW-7.9: "`if (!devstats.value) return;`".
            if settings.devstats != 0.0 {
                out.push(ScreenPic::DevStats(frame.dev));
            }
            self.quakespasm_corner(settings, frame.time, &mut out);
        }
        out
    }

    /// QuakeSpasm's `SCR_DrawFPS` and `SCR_DrawClock` (VIEW-7.8): the rate taken over the
    /// views drawn once more than 0.75 seconds have passed, its statics reset when the clock
    /// or the count went back, then drawn with `scr_showfps`; the clock with `scr_clock` 1.
    fn quakespasm_corner(
        &mut self,
        settings: &ScreenSettings,
        time: f64,
        out: &mut Vec<ScreenPic>,
    ) {
        let elapsed = self.realtime - self.rate_time;
        let frames = self.frames.saturating_sub(self.rate_frames);
        // "`if (elapsed_time < 0 || frames < 0) { ... return; }`" leaves `SCR_DrawFPS` alone.
        let went_back = elapsed < 0.0 || frames < 0;
        if went_back {
            self.rate_time = self.realtime;
            self.rate_frames = self.frames;
        } else if elapsed > RATE_PERIOD {
            self.rate = i64_to_f64(frames) / elapsed;
            self.rate_time = self.realtime;
            self.rate_frames = self.frames;
        }
        if settings.showfps != 0.0 && !went_back {
            let row = if settings.clock == 0.0 {
                Row::Bottom
            } else {
                Row::AboveClock
            };
            out.push(ScreenPic::FrameRate(self.rate, row));
        }
        #[expect(
            clippy::float_cmp,
            reason = "spec VIEW-7.8: SCR_DrawClock's `scr_clock.value == 1`, exactly"
        )]
        let clock = settings.clock == 1.0;
        if clock {
            let whole = double_to_int(time);
            out.push(ScreenPic::Clock(
                double_to_int(time / f64::from(SECONDS_A_MINUTE)),
                whole.wrapping_rem(SECONDS_A_MINUTE),
            ));
        }
    }

    /// `R_SetupFrame`'s "`r_framecount++;`": a view drawn, in any branch of the screen.
    pub(crate) const fn render(&mut self) {
        self.frames = self.frames.saturating_add(1);
    }

    /// QuakeWorld's `Host_Frame`'s "`fps_count++;`", after the screen is drawn.
    pub(crate) const fn count_frame(&mut self) {
        self.fps_count = self.fps_count.saturating_add(1);
    }
}

/// A count of views as a double, as C converts `frames` in "`frames / elapsed_time`".
#[expect(
    clippy::cast_precision_loss,
    reason = "spec VIEW-7.8: C's int to double conversion of a frame count"
)]
const fn i64_to_f64(n: i64) -> f64 {
    n as f64
}

/// C's double to int conversion, toward zero, of `cl.time` (VIEW-7.8).
#[expect(
    clippy::cast_possible_truncation,
    reason = "spec VIEW-7.8: `(int)cl.time` and `minutes = cl.time / 60` convert toward zero"
)]
const fn double_to_int(value: f64) -> i32 {
    value as i32
}

#[cfg(test)]
mod tests {
    use super::{
        DevStats, Layout, Link, Pause, Row, ScreenFrame, ScreenPic, ScreenSettings, ScreenState,
        Source,
    };

    fn frame(frametime: f32, link: Link) -> ScreenFrame {
        ScreenFrame {
            frametime,
            link,
            source: Source::Server,
            pause: Pause::Running,
            layout: Layout::GlQuake,
            time: 0.0,
            dev: DevStats::default(),
        }
    }

    // spec VIEW-7.1: id's defaults, read by name
    #[test]
    fn the_settings_have_ids_defaults_and_read_by_name() {
        let defaults = ScreenSettings::default();
        assert_eq!(
            [
                defaults.conspeed,
                defaults.centertime,
                defaults.printspeed,
                defaults.notifytime,
                defaults.showram,
                defaults.showturtle,
                defaults.showpause,
                defaults.show_fps,
                defaults.showfps,
                defaults.clock,
            ],
            [300.0, 2.0, 8.0, 3.0, 1.0, 0.0, 1.0, 0.0, 0.0, 0.0]
        );
        let read = ScreenSettings::read(|name| match name {
            "scr_conspeed" => 1.0,
            "scr_centertime" => 2.0,
            "scr_printspeed" => 3.0,
            "con_notifytime" => 4.0,
            "showram" => 5.0,
            "showturtle" => 6.0,
            "showpause" => 7.0,
            "show_fps" => 8.0,
            "scr_showfps" => 9.0,
            "scr_clock" => 10.0,
            _ => 0.0,
        });
        assert_eq!(
            [
                read.conspeed,
                read.centertime,
                read.printspeed,
                read.notifytime,
                read.showram,
                read.showturtle,
                read.showpause,
                read.show_fps,
                read.showfps,
                read.clock,
            ],
            [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0]
        );
    }

    // spec VIEW-7.2: `showram`, on by default, draws nothing
    // spec VIEW-7.3: the turtle from the third slow frame in a row, the count kept while
    // `showturtle` is 0
    #[test]
    fn the_turtle_shows_after_three_slow_frames() {
        let mut state = ScreenState::default();
        let turtle = ScreenSettings {
            showturtle: 1.0,
            ..ScreenSettings::default()
        };
        let shown = |state: &mut ScreenState, settings: &ScreenSettings, frametime: f32| {
            state.received();
            state.pics(settings, frame(frametime, Link::Quake))
        };
        assert!(shown(&mut state, &turtle, 0.1).is_empty());
        assert!(shown(&mut state, &turtle, 0.1).is_empty());
        assert_eq!(shown(&mut state, &turtle, 0.1), [ScreenPic::Turtle]);
        assert!(shown(&mut state, &turtle, 0.099).is_empty(), "reset");
        assert!(shown(&mut state, &turtle, 0.2).is_empty());
        assert!(shown(&mut state, &turtle, 0.2).is_empty());
        // `showturtle 0` leaves the count; the next slow frame with it set is the third.
        assert!(shown(&mut state, &ScreenSettings::default(), 0.01).is_empty());
        assert_eq!(shown(&mut state, &turtle, 0.2), [ScreenPic::Turtle]);
    }

    // spec VIEW-7.4: Quake's net shows from 0.3 seconds with no message, never over a demo;
    // QuakeWorld's from 63 sequences unanswered
    #[test]
    fn the_net_shows_when_the_server_is_quiet() {
        let settings = ScreenSettings::default();
        let mut state = ScreenState::default();
        state.received();
        state.advance(0.25);
        assert!(state.pics(&settings, frame(0.25, Link::Quake)).is_empty());
        state.advance(0.05);
        assert_eq!(
            state.pics(&settings, frame(0.05, Link::Quake)),
            [ScreenPic::Net]
        );
        let demo = ScreenFrame {
            source: Source::Demo,
            ..frame(0.05, Link::Quake)
        };
        assert!(state.pics(&settings, demo).is_empty());
        state.received();
        assert!(state.pics(&settings, frame(0.05, Link::Quake)).is_empty());
        let qw = |unacknowledged| frame(0.0, Link::QuakeWorld { unacknowledged });
        assert!(state.pics(&settings, qw(62)).is_empty());
        assert_eq!(state.pics(&settings, qw(63)), [ScreenPic::Net]);
    }

    // spec VIEW-7.5: QuakeWorld's rate, the frames counted over the last second, after the
    // net and before the turtle; Quake's client has none
    #[test]
    fn quakeworlds_rate_is_taken_each_second() {
        let settings = ScreenSettings {
            show_fps: 1.0,
            showturtle: 1.0,
            ..ScreenSettings::default()
        };
        let mut state = ScreenState::default();
        let qw = frame(0.5, Link::QuakeWorld { unacknowledged: 0 });
        assert_eq!(state.pics(&settings, qw), [ScreenPic::Fps(0)]);
        state.count_frame();
        for _ in 0..3 {
            state.advance(0.25);
            assert_eq!(state.pics(&settings, qw).first(), Some(&ScreenPic::Fps(0)));
            state.count_frame();
        }
        state.advance(0.25);
        assert_eq!(
            state.pics(&settings, qw),
            [ScreenPic::Fps(4), ScreenPic::Turtle],
            "a second passed: four frames counted"
        );
        state.received();
        assert_eq!(
            state.pics(&settings, frame(0.5, Link::Quake)),
            [ScreenPic::Turtle]
        );
        let behind = frame(0.5, Link::QuakeWorld { unacknowledged: 63 });
        assert_eq!(
            state.pics(&settings, behind),
            [ScreenPic::Net, ScreenPic::Fps(4), ScreenPic::Turtle]
        );
    }

    // spec VIEW-7.6: the pause picture while paused with `showpause` set
    #[test]
    fn the_pause_shows_while_paused() {
        let mut state = ScreenState::default();
        let paused = ScreenFrame {
            pause: Pause::Paused,
            ..frame(0.0, Link::Quake)
        };
        assert_eq!(
            state.pics(&ScreenSettings::default(), paused),
            [ScreenPic::Pause]
        );
        let hidden = ScreenSettings {
            showpause: 0.0,
            ..ScreenSettings::default()
        };
        assert!(state.pics(&hidden, paused).is_empty());
        assert!(
            state
                .pics(&ScreenSettings::default(), frame(0.0, Link::Quake))
                .is_empty()
        );
    }

    /// A QuakeSpasm frame at `cl.time` `time`.
    fn quakespasm(time: f64) -> ScreenFrame {
        ScreenFrame {
            layout: Layout::QuakeSpasm,
            time,
            ..frame(0.0, Link::Quake)
        }
    }

    // spec VIEW-7.8: QuakeSpasm's rate is the views drawn over more than 0.75 seconds, kept
    // until the next, drawn with scr_showfps; GLQuake's layout has none
    #[test]
    fn quakespasms_rate_is_taken_over_three_quarters_of_a_second() {
        let settings = ScreenSettings {
            showfps: 1.0,
            ..ScreenSettings::default()
        };
        let mut state = ScreenState::default();
        let step = |state: &mut ScreenState, views: i32, seconds: f32| {
            for _ in 0..views {
                state.render();
            }
            state.advance(seconds);
            state.received();
            state.pics(&settings, quakespasm(0.0))
        };
        assert_eq!(
            step(&mut state, 1, 0.5),
            [ScreenPic::FrameRate(0.0, Row::Bottom)]
        );
        assert_eq!(
            step(&mut state, 2, 0.25),
            [ScreenPic::FrameRate(0.0, Row::Bottom)]
        );
        // 0.75 seconds is not past 0.75; a second is, 4 views over it.
        assert_eq!(
            step(&mut state, 1, 0.25),
            [ScreenPic::FrameRate(4.0, Row::Bottom)]
        );
        assert_eq!(
            step(&mut state, 3, 0.5),
            [ScreenPic::FrameRate(4.0, Row::Bottom)]
        );
        assert_eq!(
            step(&mut state, 3, 0.5),
            [ScreenPic::FrameRate(6.0, Row::Bottom)]
        );
        let off = state.pics(&ScreenSettings::default(), quakespasm(0.0));
        assert!(off.is_empty());
        assert!(state.pics(&settings, frame(0.0, Link::Quake)).is_empty());
        let clocked = ScreenSettings {
            clock: 2.0,
            ..settings
        };
        assert_eq!(
            state.pics(&clocked, quakespasm(0.0)),
            [ScreenPic::FrameRate(6.0, Row::AboveClock)]
        );
    }

    // spec VIEW-7.8: a clock or count that went back resets the rate's statics, drawing no
    // rate that frame, the clock still drawn
    #[test]
    fn quakespasms_rate_starts_again_when_its_clock_goes_back() {
        let settings = ScreenSettings {
            showfps: 1.0,
            clock: 1.0,
            ..ScreenSettings::default()
        };
        let mut state = ScreenState {
            rate_time: 5.0,
            rate: 9.0,
            ..ScreenState::default()
        };
        assert_eq!(
            state.pics(&settings, quakespasm(0.0)),
            [ScreenPic::Clock(0, 0)]
        );
        assert_eq!(state.rate_time, 0.0);
        let mut counted = ScreenState {
            rate_frames: 3,
            rate: 9.0,
            ..ScreenState::default()
        };
        assert_eq!(
            counted.pics(&settings, quakespasm(0.0)),
            [ScreenPic::Clock(0, 0)]
        );
        assert_eq!(counted.rate_frames, 0);
        assert_eq!(
            counted.pics(&settings, quakespasm(0.0)),
            [
                ScreenPic::FrameRate(9.0, Row::AboveClock),
                ScreenPic::Clock(0, 0)
            ]
        );
    }

    // spec VIEW-7.8: QuakeSpasm's clock with scr_clock 1 alone, the minutes and seconds of
    // cl.time, each toward zero
    #[test]
    fn quakespasms_clock_reads_the_client_time() {
        let clock = |value: f32, time: f64| {
            let settings = ScreenSettings {
                clock: value,
                ..ScreenSettings::default()
            };
            ScreenState::default().pics(&settings, quakespasm(time))
        };
        assert_eq!(clock(1.0, 125.9), [ScreenPic::Clock(2, 5)]);
        assert_eq!(clock(1.0, 59.99), [ScreenPic::Clock(0, 59)]);
        assert_eq!(clock(1.0, 3600.0), [ScreenPic::Clock(60, 0)]);
        assert!(clock(2.0, 125.9).is_empty());
        assert!(clock(0.0, 125.9).is_empty());
    }
}

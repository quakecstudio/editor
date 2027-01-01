// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/screen.c, SCR_UpdateScreen
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/gl_screen.c, SCR_UpdateScreen

//! What is drawn over the view, `SCR_UpdateScreen`: the status bar, the centre print and the
//! console (HUD, VIEW-7).

use crate::client::{CLIENT_SIGNONS, Client, hexen2};
use qc_vm::convert::{double_to_float, float_to_int};

use crate::client::game_state::GameState;
use crate::client::hexen2::{BarFrame, Intro};
use crate::client::intermission::{
    INTERMISSION_CUTSCENE, INTERMISSION_FINALE, INTERMISSION_LEVEL_END,
};
use crate::console::KeyDest;
use crate::hud::{
    CenterMode, HUD_GAME_DEATHMATCH, Hexen2Screen, HudInput, HudItem, Placed, PlayerReading, Sbar,
};
use crate::screen::{Pause, Plaque, ScreenFrame, ScreenPic, Source};
use crate::view::{CrosshairSettings, Dialect, ViewSize};

/// Hexen II's screen past the view for a frame (H2-23, H2-24).
#[derive(Clone, Debug, Default)]
struct Hexen2Hud {
    /// `Sbar_Draw`, then the plaque and the objectives.
    bar: Vec<Placed>,
    /// `SB_IntermissionOverlay`.
    overlay: Vec<Placed>,
    /// The centre print.
    center: Vec<Placed>,
}

/// The branch of `SCR_UpdateScreen` a frame takes, for the crosshair and the screen's
/// pictures, which only the ordinary one draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Branch {
    /// The intermission's, or a finale's.
    Intermission,
    /// The rest.
    Ordinary,
}

/// Whether the scoreboard is shown, `+showscores` or `-showscores` (HUD-1.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scores {
    /// `+showscores`: the scoreboard over the bar.
    Shown,
    /// `-showscores`: the bar.
    Hidden,
}

/// What is drawn over the view this frame (HUD-1 to HUD-6).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hud {
    /// The status bar, the inventory and the frag list, or the scoreboard (HUD-1, HUD-2.1).
    pub bar: Vec<Placed>,
    /// The intermission, deathmatch or finale overlay (HUD-2.2, HUD-2.3).
    pub overlay: Vec<Placed>,
    /// The centre print's characters, placed in the host's layout (HUD-3, REND-13.11).
    pub center: Vec<Placed>,
    /// Where the bar is drawn: centred, across the screen in deathmatch (HUD-1), or
    /// QuakeWorld's in the layer's own coordinates (QW-16.1).
    pub bar_layout: BarLayout,
    /// The console or its notify lines, drawn after the bar (CON-2, CON-3).
    pub console: Vec<Placed>,
    /// The menu, drawn last.
    pub menu: Vec<Placed>,
    /// The crosshair's settings and whose `view.c` places it, when the screen draws it: not
    /// over the intermission's or the finale's overlay (VIEW-6.3).
    pub crosshair: Option<(CrosshairSettings, Dialect)>,
    /// The view size the view rectangle is made for (VIEW-6.4).
    pub view_size: ViewSize,
    /// The pictures `SCR_UpdateScreen` draws over the view, in its order (VIEW-7).
    pub screen: Vec<ScreenPic>,
    /// QuakeWorld's net graph, drawn after the backtile (QW-17).
    pub net_graph: Vec<Placed>,
}

impl Hud {
    /// The console or its notify lines drawn over this frame; a console filling the screen
    /// leaves no bar, `Sbar_Draw`'s "`if (scr_con_current == vid.height) return; // console is
    /// full screen`" (HUD-1.1, QW-16.1).
    pub fn set_console(&mut self, console: Vec<Placed>) {
        let full = console.iter().any(|placed| {
            matches!(placed.item, HudItem::ConsoleBack { lines, height, .. } if lines == height)
        });
        if full {
            self.bar.clear();
        }
        self.console = console;
    }
}

/// Where the status bar is drawn and how much of the screen it leaves the view (HUD-1,
/// QW-16.1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BarLayout {
    /// Quake's, centred on a screen wider than 320.
    #[default]
    Centred,
    /// Quake's in deathmatch, from the screen's left.
    Across,
    /// QuakeWorld's `sbar.c`, its items placed on the 2D layer itself, solid or heads-up.
    QuakeWorld(Sbar),
    /// Hexen II's `sbar.c`, its items placed on the 2D layer itself, which leaves the view
    /// "`sb_lines = 36`" below size 110 (H2-23.3).
    Hexen2,
}

impl BarLayout {
    /// Whether the view fills the screen with the bar's pieces over it, QuakeWorld's
    /// `SCR_CalcRefdef` "`if (!cl_sbar.value && full) h = vid.height;`" (QW-16.1).
    #[must_use]
    pub const fn heads_up(self) -> bool {
        match self {
            Self::QuakeWorld(Sbar::HeadsUp) => true,
            Self::Centred | Self::Across | Self::QuakeWorld(Sbar::Solid) | Self::Hexen2 => false,
        }
    }
}

impl Client {
    /// Hexen II's `SCR_UpdateScreen` past the view (H2-23, H2-24), for keys going to `dest`;
    /// `None` for another game's client. In an intermission, `SB_IntermissionOverlay`, and
    /// the next intermission once a screen has lasted; else the centre print while the keys
    /// are the game's, `Sbar_Draw`, the plaque and the objectives.
    fn hexen2_hud(&mut self, screen: [i32; 2], dest: KeyDest) -> Option<Hexen2Hud> {
        let viewsize = float_to_int(self.settings.view.viewsize);
        let hexen2 = match &mut self.state {
            GameState::Hexen2(state) => Some(&mut **state),
            GameState::Quake | GameState::QuakeWorld(_) => None,
        }?;
        // "`if (cl.intermission_flags & INTERMISSION_NOT_CONNECTED) elapsed = (realtime -
        // cl.completed_time) * 20; else elapsed = (cl.time - cl.completed_time) * 20;`"
        // (H2-27.6).
        let since = match hexen2.intermission() {
            Some(screen) if screen.flags & hexen2::NOT_CONNECTED != 0 => {
                double_to_float(self.clock.realtime - f64::from(self.level.completed_time))
            }
            _ => self.clock.time - self.level.completed_time,
        };
        // H2-24.6: the intro's centre print is a plaque at the bottom.
        let center = match (dest, self.screen.center.showing(), hexen2.intro()) {
            (KeyDest::Game, Some(text), Intro::Absent) => {
                Hexen2Screen { screen }.center_string(text)
            }
            (KeyDest::Game, Some(text), Intro::Playing) => {
                Hexen2Screen { screen }.bottom_plaque(text)
            }
            _ => Vec::new(),
        };
        let frame = BarFrame {
            screen,
            time: self.clock.time,
            frametime: self.clock.frametime,
            gametype: self.level.gametype,
            scores: self
                .level
                .scores
                .get(..self.level.maxclients)
                .unwrap_or(&self.level.scores),
            viewentity: self.level.viewentity,
            viewsize,
            intermission: self.level.intermission,
        };
        if self.level.intermission != 0 {
            hexen2.resize_bar(viewsize, self.level.intermission);
            let (overlay, next) = hexen2.intermission_overlay(&frame, since);
            if let Some(number) = next.and_then(|next| hexen2.next_intermission(next)) {
                self.level.intermission = number;
                self.level.completed_time = self.clock.time;
            }
            return Some(Hexen2Hud {
                bar: Vec::new(),
                overlay,
                center: Vec::new(),
            });
        }
        let mut bar = hexen2.status_bar(&frame);
        bar.extend(hexen2.plaques(screen));
        Some(Hexen2Hud {
            bar,
            overlay: Vec::new(),
            center,
        })
    }

    /// What Quake's status bar reads, with `lines` of it shown.
    fn bar_input(&self, lines: i32) -> HudInput<'_> {
        HudInput {
            time: self.clock.time,
            items: self.player.items,
            item_gettime: &self.player.item_gettime,
            stats: &self.player.stats,
            faceanimtime: self.view.faceanimtime,
            maxclients: self.level.maxclients,
            gametype: self.level.gametype,
            scores: &self.level.scores,
            viewentity: self.level.viewentity,
            levelname: &self.level.name,
            intermission: self.level.intermission,
            completed_time: self.level.completed_time,
            showscores: self.screen.showscores,
            lines,
            game: self.game,
            teamplay: self.settings.teamplay,
        }
    }

    /// What the status bar shows of the player (AGPLAY-2.4): Hexen II's top bar's numbers, or
    /// Quake's and QuakeWorld's, which read the same stats.
    #[must_use]
    pub fn reading(&self) -> PlayerReading {
        match &self.state {
            GameState::Hexen2(hexen2) => PlayerReading::Hexen2(hexen2.bar_reading()),
            GameState::Quake | GameState::QuakeWorld(_) => {
                PlayerReading::Quake(self.bar_input(0).reading())
            }
        }
    }

    /// The status bar, the overlays and the centre print for this frame (HUD-1 to HUD-6),
    /// laid out on `screen`, the 2D layer's width and height in pixels it is drawn on, as
    /// `SCR_UpdateScreen` picks them by the intermission and whether `dest`, where the keys
    /// go, is the game (HUD-6.1).
    #[must_use]
    pub fn hud(&mut self, screen: [i32; 2], dest: KeyDest) -> Hud {
        let [_, height] = screen;
        let plaque = core::mem::take(&mut self.screen.plaque);
        // VIEW-7.8: the view is drawn before every branch of the screen.
        self.screen.state.render();
        // VIEW-6.4: `SCR_CalcRefdef`'s view size, which the bar's rows follow.
        let view_size = if self.level.intermission == 0 {
            ViewSize::Playing(self.settings.view.viewsize)
        } else {
            ViewSize::Intermission(self.settings.view.viewsize)
        };
        // QW-16: QuakeWorld's `sbar.c` in place of Quake's, for the branch of `SCR_UpdateScreen`
        // the keys and the intermission take.
        // QW-17.1: the net graph after `SCR_TileClear`, before every branch.
        let net_graph = self.quakeworld_net_graph(screen, view_size.bar_lines());
        let quake_world = self.quakeworld_bar(screen, dest);
        let hexen2_hud = self.hexen2_hud(screen, dest);
        let bar_layout = match &quake_world {
            Some((sbar, _, _)) => BarLayout::QuakeWorld(*sbar),
            None if hexen2_hud.is_some() => BarLayout::Hexen2,
            None if self.level.gametype == HUD_GAME_DEATHMATCH => BarLayout::Across,
            None => BarLayout::Centred,
        };
        // VIEW-7.7: "`else if (scr_drawloading) { SCR_DrawLoading (); Sbar_Draw (); }`", a
        // screen drawn within the command, before the host's frame counts.
        if plaque == Plaque::Shown {
            return Hud {
                bar: match hexen2_hud {
                    Some(hud) => hud.bar,
                    None => self.bar_input(view_size.bar_lines()).status_bar(height),
                },
                overlay: Vec::new(),
                center: Vec::new(),
                bar_layout,
                console: Vec::new(),
                menu: Vec::new(),
                crosshair: None,
                view_size,
                screen: vec![ScreenPic::Loading],
                net_graph,
            };
        }
        let input = self.bar_input(view_size.bar_lines());
        let center = || {
            self.screen.center.place(
                (self.clock.time, self.center_mode()),
                self.settings.layout,
                screen,
                self.settings.screen.printspeed,
                self.settings.view.crosshair.crosshair,
            )
        };
        // `SCR_UpdateScreen`: the crosshair in the branch after the intermission's and the
        // finale's, each only while the keys are the game's.
        // H2-24: Hexen II's crosshair and screen pictures are its ordinary branch's, in no
        // intermission.
        let branch = match (dest, self.level.intermission, &hexen2_hud) {
            (_, 0, Some(_)) => Branch::Ordinary,
            (_, _, Some(_))
            | (KeyDest::Game, INTERMISSION_LEVEL_END | INTERMISSION_FINALE, None) => {
                Branch::Intermission
            }
            _ => Branch::Ordinary,
        };
        let crosshair = self.crosshair(branch);
        let (bar, overlay, center) = match (dest, self.level.intermission, quake_world) {
            (_, _, None) if hexen2_hud.is_some() => hexen2_hud
                .clone()
                .map_or_default(|hud| (hud.bar, hud.overlay, hud.center)),
            // QW-16.10: QuakeWorld's screen has no cutscene's branch.
            (KeyDest::Game, INTERMISSION_LEVEL_END, Some((_, bar, overlay))) => {
                (bar, overlay, Vec::new())
            }
            (KeyDest::Game, _, Some((_, bar, overlay))) => (bar, overlay, center()),
            (KeyDest::Console | KeyDest::Menu, _, Some((_, bar, overlay))) => {
                (bar, overlay, Vec::new())
            }
            (KeyDest::Game, INTERMISSION_LEVEL_END, None) => {
                (Vec::new(), input.intermission_overlay(), Vec::new())
            }
            (KeyDest::Game, INTERMISSION_FINALE, None) => {
                (Vec::new(), input.intermission_overlay(), center())
            }
            (KeyDest::Game, INTERMISSION_CUTSCENE, None) => (Vec::new(), Vec::new(), center()),
            (KeyDest::Game, _, None) => (input.status_bar(height), Vec::new(), center()),
            (KeyDest::Console | KeyDest::Menu, _, None) => {
                (input.status_bar(height), Vec::new(), Vec::new())
            }
        };
        // VIEW-7: the ordinary branch's pictures, then QuakeWorld's `fps_count++` after the
        // screen.
        let pics = match branch {
            Branch::Intermission => Vec::new(),
            Branch::Ordinary => self.pictures(),
        };
        self.screen.state.count_frame();
        // `SCR_ShowPics_Draw`, in no intermission.
        let shown = match self.level.intermission {
            0 => self.placed_pictures(screen),
            _ => Vec::new(),
        };
        Hud {
            bar,
            overlay: overlay.into_iter().chain(shown).collect(),
            center,
            bar_layout,
            console: Vec::new(),
            menu: Vec::new(),
            crosshair,
            view_size,
            screen: pics,
            net_graph,
        }
    }

    /// The crosshair of a frame that takes `branch`, `None` for none.
    fn crosshair(&self, branch: Branch) -> Option<(CrosshairSettings, Dialect)> {
        let dialect = self.dialect();
        // H2-25.14: "`if (crosshair.integer && !cls.demoplayback)`".
        let playback_hides_crosshair = match dialect {
            Dialect::Hexen2 => self.playback.is_some(),
            Dialect::Quake | Dialect::QuakeWorld => false,
        };
        match branch {
            Branch::Intermission => None,
            Branch::Ordinary if playback_hides_crosshair => None,
            Branch::Ordinary => Some((self.settings.view.crosshair, dialect)),
        }
    }

    /// The pictures over the view (VIEW-7): a slow frame, a silent server, the pause and the counts.
    fn pictures(&mut self) -> Vec<ScreenPic> {
        let frame = ScreenFrame {
            frametime: self.clock.frametime,
            link: self.state.link(),
            // QW-26.5: QuakeWorld's "`if (cls.demoplayback) return;`".
            source: if self.playback.is_some() || self.quakeworld_demo_playing() {
                Source::Demo
            } else {
                Source::Server
            },
            pause: if self.level.paused {
                Pause::Paused
            } else {
                Pause::Running
            },
            layout: self.settings.layout,
            time: f64::from(self.clock.time),
            dev: self.counts.stats,
        };
        self.screen.state.pics(&self.settings.screen, frame)
    }

    /// `SCR_BeginLoadingPlaque` (VIEW-7.7): with the client connected and signed on, the
    /// centre print's time is up and the next screen is the loading plaque's; whether it is.
    /// The host stops the sounds, clears the notify lines, puts the console away and holds
    /// that screen until the new level's signon ends. Quake's `Host_Reconnect_f` asks for it
    /// as the server changes level; QuakeWorld's client, whose connection has no such
    /// signon, never does.
    pub fn begin_loading_plaque(&mut self) -> bool {
        if self.signon != CLIENT_SIGNONS {
            return false;
        }
        self.screen.center.time_up();
        self.screen.plaque = Plaque::Shown;
        true
    }

    /// How the centre print is shown: typed out through an intermission (HUD-3.3), else for
    /// its time (HUD-3.2).
    const fn center_mode(&self) -> CenterMode {
        if self.level.intermission == 0 {
            CenterMode::Timed
        } else {
            CenterMode::Intermission
        }
    }
}

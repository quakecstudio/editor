// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/view.c, V_UpdatePalette, V_CalcRefdef, V_RenderView, V_Init

//! The frame's view: the eye, the weapon and the screen's colour, from the client's state (VIEW-2
//! to VIEW-4).

use crate::client::Client;
use crate::client::game_state::GameState;
use crate::client::player::stat;
use crate::client::quakeworld::{SimulatedView, Stage};
use crate::entity::Entity;
use crate::scene::Scene;
use crate::view::{
    Body, Camera, Contents, Dialect, Drift, DriftRules, Footing, Hexen2View, Motion, Refdef,
    ViewGame, ViewInput, ViewState,
};

/// `v_cshift`'s word that is the percent, `Cmd_Argv(4)` (VIEW-4.9).
const SHIFT_PERCENT_WORD: usize = 4;
/// `v_cshift`'s words that are the colour, `Cmd_Argv(1)` to `Cmd_Argv(3)` (VIEW-4.9).
const SHIFT_COLOR_WORDS: [usize; 3] = [1, 2, 3];

impl Client {
    /// `cl.viewangles`.
    #[must_use]
    pub const fn viewangles(&self) -> [f32; 3] {
        self.player.viewangles
    }

    /// Sets `cl.viewangles`, as the host's input does.
    pub const fn set_viewangles(&mut self, angles: [f32; 3]) {
        self.player.viewangles = angles;
    }

    /// `V_cshift_f` (VIEW-4.9), the `v_cshift` command of `words`: "`cshift_empty.destcolor[0]
    /// = atoi(Cmd_Argv(1));`" and the next two, then "`cshift_empty.percent =
    /// atoi(Cmd_Argv(4));`", a word not given `""`, so 0.
    pub fn color_shift(&mut self, words: &[Vec<u8>]) {
        let arg = |n: usize| words.get(n).map_or(0, |word| qs_sim::atoi(word));
        self.view
            .set_empty_shift(SHIFT_COLOR_WORDS.map(arg), arg(SHIFT_PERCENT_WORD));
    }

    /// `V_BonusFlash_f` (VIEW-4.2), the `bf` command.
    pub fn bonus_flash(&mut self) {
        self.view.bonus_flash();
    }

    /// `V_StartPitchDrift` (VIEW-2.1), the `centerview` command.
    pub fn start_pitch_drift(&mut self) {
        self.view
            .start_pitch_drift(self.clock.time, &self.settings.view);
    }

    /// `V_StopPitchDrift` (VIEW-2.1): the player looked for themselves.
    pub fn stop_pitch_drift(&mut self) {
        self.view.stop_pitch_drift(self.clock.time);
    }

    /// The view state (VIEW).
    #[must_use]
    pub const fn view(&self) -> &ViewState {
        &self.view
    }

    /// Whose view this is: Quake's, QuakeWorld's (VIEW-5) or Hexen II's (H2-25).
    pub(super) const fn dialect(&self) -> Dialect {
        match self.state {
            GameState::QuakeWorld(_) => Dialect::QuakeWorld,
            GameState::Hexen2(_) => Dialect::Hexen2,
            GameState::Quake => Dialect::Quake,
        }
    }

    /// `R_SetupFrame`'s "`V_SetContentsColor (r_viewleaf->contents);`" and "`V_CalcBlend ();`"
    /// (VIEW-4.10): `contents`, the drawn map's leaf at `scene`'s eye, tints the view and
    /// `scene`'s blend is made again. A frame whose view is not rendered keeps the tint it had,
    /// as id's `V_RenderView` returns before `R_SetupFrame`.
    pub fn tint(&mut self, scene: &mut Scene, contents: Contents) {
        if !self.renders_view() {
            return;
        }
        let dialect = self.dialect();
        self.view
            .set_contents(contents, dialect, &self.settings.view);
        scene.blend = self.blend();
    }

    /// Whether a view is rendered this frame (VIEW-3.9): the view entity has arrived, and a
    /// QuakeWorld client is active, "`if (cls.state != ca_active) return;`".
    fn renders_view(&self) -> bool {
        self.entities.get(self.level.viewentity).is_some()
            && match &self.state {
                GameState::QuakeWorld(state) => Some(&**state),
                GameState::Quake | GameState::Hexen2(_) => None,
            }
            .is_none_or(|qw| qw.stage() == Stage::Active)
    }

    /// Whose view the frame is: QuakeWorld's from its simulated player, Hexen II's from
    /// `cl.v`, else Quake's.
    fn view_game(&self, quake_world: Option<SimulatedView>) -> ViewGame {
        match (
            quake_world,
            match &self.state {
                GameState::Hexen2(state) => Some(&**state),
                GameState::Quake | GameState::QuakeWorld(_) => None,
            },
        ) {
            (Some(sim), _) => ViewGame::QuakeWorld(sim.view),
            (None, Some(h2)) => ViewGame::Hexen2(Hexen2View {
                motion: Motion::of(h2.inventory("movetype").unwrap_or(0.0)),
            }),
            (None, None) => ViewGame::Quake,
        }
    }

    /// Whether the player is dead: Quake's "`cl.stats[STAT_HEALTH] <= 0`" (VIEW-3.2,
    /// REND-4.11), Hexen II's "`cl.v.health <= 0`", the float `svc_update_inv` sent (H2-25.1).
    pub(super) fn body(&self) -> Body {
        let dead = match match &self.state {
            GameState::Hexen2(state) => Some(&**state),
            GameState::Quake | GameState::QuakeWorld(_) => None,
        } {
            Some(h2) => h2.inventory("health").unwrap_or(0.0) <= 0.0,
            None => self.player.stats[stat::HEALTH] <= 0,
        };
        if dead { Body::Dead } else { Body::Alive }
    }

    /// `V_RenderView` (VIEW-3.9): nothing before the map's entities arrive; while paused,
    /// Quake's and Hexen II's previous view stands, "`if (!cl.paused) V_CalcRefdef ();`", where
    /// QuakeWorld's has no such test. The drifts are `V_CalcRefdef`'s, so none runs in an
    /// intermission or while that view stands (VIEW-2.2, H2-25.4).
    pub(super) fn render_view(&mut self) -> Refdef {
        let Some(entity) = self.entities.get(self.level.viewentity).copied() else {
            return Refdef::default();
        };
        let intermission = self.level.intermission != 0;
        if !intermission
            && self.level.paused
            && match &self.state {
                GameState::QuakeWorld(_) => false,
                GameState::Quake | GameState::Hexen2(_) => true,
            }
        {
            return self.drawn.view;
        }
        let refdef = self.calc_view(&entity);
        self.drawn.view = refdef;
        refdef
    }

    /// `V_CalcIntermissionRefdef`, or the drifts and `V_CalcRefdef`, for the view `entity`.
    fn calc_view(&mut self, entity: &Entity) -> Refdef {
        let intermission = self.level.intermission != 0;
        // CLIENT-10.7: "`if (noclip_anglehack || !cl.onground || cls.demoplayback )`": while a
        // demo plays the pitch drifts no more than in the air, and the drift is forgotten.
        // QW-26.5: QuakeWorld's "`if (view_message->onground == -1 || cls.demoplayback )`".
        let footing = if self.playback.is_some() || self.quakeworld_demo_playing() {
            Footing::InAir
        } else {
            self.player.onground
        };
        let quake_world = self.quakeworld_view();
        let game = self.view_game(quake_world);
        let drift = match quake_world {
            // VIEW-5.3: toward 0, by the last command sent's `forwardmove`.
            Some(SimulatedView { forwardmove, .. }) => Drift {
                time: self.clock.time,
                frametime: self.clock.frametime,
                footing,
                forwardmove,
                rules: DriftRules::QuakeWorld,
            },
            None => Drift {
                time: self.clock.time,
                frametime: self.clock.frametime,
                footing,
                forwardmove: self.player.forwardmove,
                rules: match (game, &self.state) {
                    // H2-25.3: held while flying or passing through walls, a move counted
                    // from the haste.
                    (ViewGame::Hexen2(view), GameState::Hexen2(h2)) => DriftRules::Hexen2 {
                        idealpitch: self.player.idealpitch,
                        motion: view.motion,
                        hasted: h2.inventory("hasted").unwrap_or(0.0),
                    },
                    (
                        ViewGame::Quake | ViewGame::QuakeWorld(_) | ViewGame::Hexen2(_),
                        GameState::Quake | GameState::QuakeWorld(_) | GameState::Hexen2(_),
                    ) => DriftRules::Quake {
                        idealpitch: self.player.idealpitch,
                    },
                },
            },
        };
        // H2-25.4: "`if (!cl.v.cameramode) { V_DriftPitch (); V_DriftRoll (); }`".
        let camera = match &self.state {
            GameState::Hexen2(state) => Some(&**state),
            GameState::Quake | GameState::QuakeWorld(_) => None,
        }
        .map_or(Camera::Own, |h2| {
            Camera::of(h2.inventory("cameramode").unwrap_or(0.0))
        });
        if !intermission && camera == Camera::Own {
            self.view
                .drift_pitch(&drift, &mut self.player.viewangles, &self.settings.view);
        }
        // H2-25.4: `V_DriftRoll` returns "`if (cl.v.movetype == MOVETYPE_NOCLIP ||
        // cls.demoplayback)`".
        let hexen2_view = match game {
            ViewGame::Hexen2(view) => Some(view),
            ViewGame::Quake | ViewGame::QuakeWorld(_) => None,
        };
        if let (Some(view), Camera::Own, None) = (hexen2_view, camera, &self.playback)
            && !intermission
            && view.motion != Motion::Noclip
            && let Some(h2) = match &self.state {
                GameState::Hexen2(state) => Some(&**state),
                GameState::Quake | GameState::QuakeWorld(_) => None,
            }
        {
            self.view.drift_roll(
                self.clock.frametime,
                h2.idealroll(),
                &mut self.player.viewangles,
                &self.settings.view,
            );
        }
        let input = ViewInput {
            time: self.clock.time,
            frametime: self.clock.frametime,
            steptime: self.clock.time - self.clock.old_time,
            // VIEW-5.1: QuakeWorld's eye is `cl.simorg`, not the view entity, which a mod may
            // leave without a model and so never relinked.
            origin: quake_world.map_or(entity.origin, |sim| sim.origin),
            entity_angles: entity.angles,
            // VIEW-5.1: QuakeWorld's view turns by `cl.simangles`, which the prediction copied
            // from `cl.viewangles` before the drift.
            viewangles: quake_world.map_or(self.player.viewangles, |sim| sim.angles),
            velocity: quake_world.map_or(self.player.velocity, |sim| sim.velocity),
            viewheight: self.player.viewheight,
            punchangle: self.player.punchangle,
            onground: self.player.onground,
            body: self.body(),
            intermission,
            weapon: (
                usize::try_from(self.player.stats[stat::WEAPON]).unwrap_or(0),
                self.player.stats[stat::WEAPONFRAME],
            ),
            game,
        };
        let refdef = self.view.render(&input, &self.settings.view);
        if let Some(entity) = self.entities.get_mut(self.level.viewentity) {
            entity.angles = refdef.entity_angles;
        }
        refdef
    }

    /// `V_UpdatePalette`'s state each frame (VIEW-4.4, VIEW-4.5): Hexen II's powerup tint
    /// from `cl.v.artifact_active` (H2-25.10), its `cls.state == ca_active` always so for a
    /// client that is connected, as `ca_active` is `ca_connected` there.
    pub(super) fn update_palette(&mut self) {
        match match &self.state {
            GameState::Hexen2(state) => Some(&**state),
            GameState::Quake | GameState::QuakeWorld(_) => None,
        } {
            Some(h2) => self
                .view
                .powerup_shift_hexen2(h2.inventory("artifact_active").unwrap_or(0.0)),
            None => self.view.powerup_shift(self.player.items),
        }
        self.view.fade(self.clock.frametime);
    }

    /// `V_CalcBlend` (VIEW-4.6): Quake's by `gl_cshiftpercent`, or Hexen II's (H2-25.11).
    pub(super) fn blend(&mut self) -> [f32; 4] {
        match self.state {
            GameState::Hexen2(_) => self.view.blend_hexen2(),
            GameState::Quake | GameState::QuakeWorld(_) => {
                self.view.blend(self.settings.view.cshiftpercent)
            }
        }
    }
}

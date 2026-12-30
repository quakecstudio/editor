// SPDX-License-Identifier: GPL-3.0-or-later

//! The state a client keeps for its game alone (ADR-0033): none for Quake, QuakeWorld's
//! (QW-14) or Hexen II's (H2-18), fixed when the client is made.

use qs_units::Vec3;

use super::hexen2::{H2_EF_NODRAW, NO_MENUS};
use super::{Hexen2, Looks, ParseError, QuakeWorld, Stage};
use crate::scene::{DrawLooks, ParticleTexture, StyleRates, Wearing};
use crate::screen::Link;
use crate::view::{Dialect, RefdefBounds};

/// The client's own state for the game it plays; one game's, never two.
#[derive(Clone, Debug, Default)]
pub enum GameState {
    /// Quake keeps nothing of its own.
    #[default]
    Quake,
    /// QuakeWorld's client state (QW-14).
    QuakeWorld(Box<QuakeWorld>),
    /// Hexen II's client state (H2-18).
    Hexen2(Box<Hexen2>),
}

/// A game's own command given to a client of another game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameStateError {
    /// A QuakeWorld command (a demo played or recorded, a server connected to) given to a
    /// client of another game, which has no QuakeWorld state.
    NotQuakeWorld,
}

impl core::fmt::Display for GameStateError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::NotQuakeWorld => write!(f, "a QuakeWorld command for a client of another game"),
        }
    }
}

impl core::error::Error for GameStateError {}

/// [`GameState`] borrowed to change: each game's state, but never another game's in its place.
#[derive(Debug)]
pub enum GameStateMut<'a> {
    /// Quake keeps nothing of its own.
    Quake,
    /// QuakeWorld's client state (QW-14).
    QuakeWorld(&'a mut QuakeWorld),
    /// Hexen II's client state (H2-18).
    Hexen2(&'a mut Hexen2),
}

impl GameState {
    /// Itself, to change in place.
    pub(super) fn as_mut(&mut self) -> GameStateMut<'_> {
        match self {
            Self::Quake => GameStateMut::Quake,
            Self::QuakeWorld(state) => GameStateMut::QuakeWorld(state),
            Self::Hexen2(state) => GameStateMut::Hexen2(state),
        }
    }

    /// The game it is the state of.
    #[must_use]
    pub const fn game(&self) -> qc_progs::Game {
        match self {
            Self::Quake => qc_progs::Game::Quake,
            Self::QuakeWorld(_) => qc_progs::Game::QuakeWorld,
            Self::Hexen2(_) => qc_progs::Game::Hexen2,
        }
    }

    /// QuakeWorld's state, `None` for another game's.
    #[must_use]
    pub fn quake_world(&self) -> Option<&QuakeWorld> {
        match self {
            Self::QuakeWorld(qw) => Some(qw),
            Self::Quake | Self::Hexen2(_) => None,
        }
    }

    /// QuakeWorld's state to change, `None` for another game's.
    pub fn quake_world_mut(&mut self) -> Option<&mut QuakeWorld> {
        match self {
            Self::QuakeWorld(qw) => Some(qw),
            Self::Quake | Self::Hexen2(_) => None,
        }
    }

    /// Hexen II's state, `None` for another game's.
    #[must_use]
    pub fn hexen2(&self) -> Option<&Hexen2> {
        match self {
            Self::Hexen2(h2) => Some(h2),
            Self::Quake | Self::QuakeWorld(_) => None,
        }
    }

    /// Hexen II's state to change, `None` for another game's.
    pub fn hexen2_mut(&mut self) -> Option<&mut Hexen2> {
        match self {
            Self::Hexen2(h2) => Some(h2),
            Self::Quake | Self::QuakeWorld(_) => None,
        }
    }

    /// Whose view and status bar it has.
    pub(super) const fn dialect(&self) -> Dialect {
        match self {
            Self::QuakeWorld(_) => Dialect::QuakeWorld,
            Self::Hexen2(_) => Dialect::Hexen2,
            Self::Quake => Dialect::Quake,
        }
    }

    /// The bounds its `V_CalcRefdef` holds the view's settings to.
    pub(super) const fn refdef_bounds(&self) -> RefdefBounds {
        match self {
            Self::Hexen2(_) => RefdefBounds::Hexen2,
            Self::Quake | Self::QuakeWorld(_) => RefdefBounds::Quake,
        }
    }

    /// Whether a game of several players holds the eye's offsets at 0; QuakeWorld's does not.
    pub(super) const fn holds_eye_offsets(&self) -> bool {
        match self {
            Self::QuakeWorld(_) => false,
            Self::Quake | Self::Hexen2(_) => true,
        }
    }

    /// Whether entities are drawn between their last two messages. QW-14.16: QuakeWorld's
    /// client draws each where its latest packet put it.
    pub(super) const fn interpolates(&self) -> bool {
        match self {
            Self::QuakeWorld(_) => false,
            Self::Quake | Self::Hexen2(_) => true,
        }
    }

    /// Whether the relink leaves the models' trails. QuakeWorld's client left them in
    /// `CL_LinkPacketEntities` (QW-14.16).
    pub(super) const fn trails_when_relinked(&self) -> bool {
        match self {
            Self::QuakeWorld(_) => false,
            Self::Quake | Self::Hexen2(_) => true,
        }
    }

    /// Whether the frame takes QuakeSpasm's `devstats` (VIEW-7.10).
    pub(super) const fn counts_devstats(&self) -> bool {
        match self {
            Self::QuakeWorld(_) => false,
            Self::Quake | Self::Hexen2(_) => true,
        }
    }

    /// Whether its demos are recorded as Quake's are; QuakeWorld has its own (QW-14.9).
    pub(super) const fn records_quake_demos(&self) -> bool {
        match self {
            Self::QuakeWorld(_) => false,
            Self::Quake | Self::Hexen2(_) => true,
        }
    }

    /// Whether the last view stands while paused, "`if (!cl.paused) V_CalcRefdef ();`"
    /// (VIEW-3.9); QuakeWorld's has no such test.
    pub(super) const fn holds_paused_view(&self) -> bool {
        match self {
            Self::QuakeWorld(_) => false,
            Self::Quake | Self::Hexen2(_) => true,
        }
    }

    /// Whether the view is rendered: a QuakeWorld client's only once active,
    /// "`if (cls.state != ca_active) return;`".
    pub(super) fn renders_view(&self) -> bool {
        match self {
            Self::QuakeWorld(qw) => qw.stage() == Stage::Active,
            Self::Quake | Self::Hexen2(_) => true,
        }
    }

    /// Whether there is a second view for `lcd_x` (VIEW-6.8): neither QuakeWorld's
    /// `V_RenderView` nor Hexen II's has one (H2-25.8).
    pub(super) const fn has_second_view(&self) -> bool {
        match self {
            Self::Quake => true,
            Self::QuakeWorld(_) | Self::Hexen2(_) => false,
        }
    }

    /// Where a QuakeWorld client's prediction has its player, `cl.simorg` (QW-14.17); `None`
    /// for a game that predicts nothing.
    pub(super) fn simulated_origin(&self) -> Option<Vec3> {
        match self {
            Self::QuakeWorld(qw) => Some(qw.simorg()),
            Self::Quake | Self::Hexen2(_) => None,
        }
    }

    /// The player's own entity, when the client predicts where that is.
    pub(super) fn predicted_entity(&self) -> Option<usize> {
        match self {
            Self::QuakeWorld(qw) => Some(qw.playernum().entity()),
            Self::Quake | Self::Hexen2(_) => None,
        }
    }

    /// Whether a QuakeWorld spectator watches with no weapon drawn, `!Cam_DrawViewModel()`
    /// (QW-19.8).
    pub(super) fn watches_without_weapon(&self) -> bool {
        match self {
            Self::QuakeWorld(qw) => !qw.cam_draw_view_model(),
            Self::Quake | Self::Hexen2(_) => false,
        }
    }

    /// Whether the ring of shadows hides the weapon (REND-4.11). H2-25.2: Hexen II draws it,
    /// "`//rjr (cl.items & IT_INVISIBILITY) ||`".
    pub(super) const fn hides_invisible_weapon(&self) -> bool {
        match self {
            Self::Hexen2(_) => false,
            Self::Quake | Self::QuakeWorld(_) => true,
        }
    }

    /// The field `name` of the player's edict, which Hexen II alone sends (`svc_update_inv`):
    /// 0 for one it has not sent, and `None` in another game.
    pub(super) fn edict_field(&self, name: &str) -> Option<f32> {
        match self {
            Self::Hexen2(h2) => Some(h2.inventory(name).unwrap_or(0.0)),
            Self::Quake | Self::QuakeWorld(_) => None,
        }
    }

    /// The roll the view drifts to (H2-25.4), in Hexen II alone.
    pub(super) fn idealroll(&self) -> Option<f32> {
        match self {
            Self::Hexen2(h2) => Some(h2.idealroll()),
            Self::Quake | Self::QuakeWorld(_) => None,
        }
    }

    /// Whether entity `i` stays when the latest message leaves it out: a Hexen II entity the
    /// frames have, `BE_ON` (H2-20.1).
    pub(super) fn keeps(&self, i: usize) -> bool {
        match self {
            Self::Hexen2(h2) => h2.kept(i),
            Self::Quake | Self::QuakeWorld(_) => false,
        }
    }

    /// Whether an entity of `effects` is not drawn, H2-20.5: "`if (ent->effects & EF_NODRAW)
    /// continue;`".
    pub(super) const fn hides(&self, effects: i32) -> bool {
        match self {
            Self::Hexen2(_) => effects & H2_EF_NODRAW != 0,
            Self::Quake | Self::QuakeWorld(_) => false,
        }
    }

    /// How entity `i` is drawn, in Hexen II alone.
    pub(super) fn entity_looks(&self, i: usize) -> Option<DrawLooks> {
        match self {
            Self::Hexen2(h2) => h2.entity(i).map(|entity| entity.looks.draw()),
            Self::Quake | Self::QuakeWorld(_) => None,
        }
    }

    /// How static entity `i` is drawn, in Hexen II alone.
    pub(super) fn static_looks(&self, i: usize) -> Option<DrawLooks> {
        match self {
            Self::Hexen2(h2) => h2.static_looks(i).map(Looks::draw),
            Self::Quake | Self::QuakeWorld(_) => None,
        }
    }

    /// How the weapon of the player `viewentity` is drawn, in Hexen II alone.
    pub(super) fn weapon_looks(&self, viewentity: usize) -> Option<DrawLooks> {
        match self {
            Self::Hexen2(h2) => {
                let (_, colorshade) = h2.view_looks();
                Some(DrawLooks {
                    drawflags: i32::from(h2.weapon_drawflags(viewentity)),
                    colorshade,
                    ..DrawLooks::default()
                })
            }
            Self::Quake | Self::QuakeWorld(_) => None,
        }
    }

    /// What its players are drawn in.
    pub(super) fn wearing(&self) -> Wearing {
        match self {
            Self::QuakeWorld(qw) => qw.wearing(),
            Self::Hexen2(h2) => h2.wearing(),
            Self::Quake => Wearing::Colors,
        }
    }

    /// The picture its particles are drawn with.
    pub(super) const fn particle_texture(&self) -> ParticleTexture {
        match self {
            Self::Hexen2(_) => ParticleTexture::Hexen2,
            Self::Quake | Self::QuakeWorld(_) => ParticleTexture::Quake,
        }
    }

    /// How fast its light styles run.
    pub(super) const fn style_rates(&self) -> StyleRates {
        match self {
            Self::Hexen2(_) => StyleRates::Hexen2,
            Self::Quake | Self::QuakeWorld(_) => StyleRates::Quake,
        }
    }

    /// The link to the server, whose trouble the screen shows (VIEW-7).
    pub(super) const fn link(&self) -> Link {
        match self {
            Self::QuakeWorld(qw) => Link::QuakeWorld {
                unacknowledged: qw.unacknowledged(),
            },
            Self::Quake | Self::Hexen2(_) => Link::Quake,
        }
    }

    /// Whether an intermission can stand behind the menus with no server, as Hexen II's does
    /// (H2-27.6).
    pub(super) const fn has_menu_intermission(&self) -> bool {
        match self {
            Self::Hexen2(_) => true,
            Self::Quake | Self::QuakeWorld(_) => false,
        }
    }

    /// Whether the intermission hides the console and the menus,
    /// "`if (!(cl.intermission_flags & INTERMISSION_NO_MENUS))`" (H2-27.6).
    pub(super) fn intermission_hides_menus(&self) -> bool {
        match self {
            Self::Hexen2(h2) => h2
                .intermission()
                .is_some_and(|screen| screen.flags & NO_MENUS != 0),
            Self::Quake | Self::QuakeWorld(_) => false,
        }
    }

    /// Tells Hexen II where the view stands, `r_origin` (H2-21.4).
    pub(super) fn set_view_origin(&mut self, origin: Vec3) {
        match self {
            Self::Hexen2(h2) => h2.set_view_origin(origin),
            Self::Quake | Self::QuakeWorld(_) => {}
        }
    }

    /// The `Host_Error` Hexen II's last screen raised (H2-24.5), taken.
    pub(super) fn take_screen_error(&mut self) -> Option<ParseError> {
        match self {
            Self::Hexen2(h2) => h2.take_screen_error(),
            Self::Quake | Self::QuakeWorld(_) => None,
        }
    }

    /// Hexen II's state taken out, to be used beside the client and put back with
    /// [`Self::Hexen2`]; Quake's left in its place meanwhile. Another game's state stays.
    pub(super) fn take_hexen2(&mut self) -> Option<Box<Hexen2>> {
        match core::mem::take(self) {
            Self::Hexen2(h2) => Some(h2),
            other @ (Self::Quake | Self::QuakeWorld(_)) => {
                *self = other;
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "test code: a failed unwrap is the failure"
    )]

    use qc_progs::Game;
    use qs_vfs::{Hexen2Edition, MissionPack};

    use super::super::{Client, MissionPacks};
    use super::GameState;

    // ADR-0033: a QuakeWorld client keeps QuakeWorld's state alone, and a Quake client none.
    #[test]
    fn quake_and_quakeworld_clients_hold_only_their_own_state() {
        let quake = Client::new(MissionPacks::Standard);
        assert!(matches!(quake.game_state(), GameState::Quake));
        assert_eq!(quake.progs_game(), Game::Quake);
        assert!(quake.game_state().quake_world().is_none());
        assert!(quake.game_state().hexen2().is_none());
        let qw = Client::quake_world(MissionPacks::Standard, 0, 0);
        assert!(matches!(qw.game_state(), GameState::QuakeWorld(_)));
        assert_eq!(qw.progs_game(), Game::QuakeWorld);
        assert!(qw.game_state().quake_world().is_some());
        assert!(qw.game_state().hexen2().is_none());
        assert_eq!(qw.for_same_server().progs_game(), Game::QuakeWorld);
    }

    // ADR-0033: a Hexen II client keeps Hexen II's state alone.
    #[test]
    fn a_hexen2_client_holds_only_its_own_state() {
        let mut h2 = Client::hexen2(Hexen2Edition::Registered, MissionPack::Absent);
        assert!(matches!(h2.game_state(), GameState::Hexen2(_)));
        assert_eq!(h2.progs_game(), Game::Hexen2);
        assert!(h2.game_state().quake_world().is_none());
        assert!(h2.hexen2_state_mut().is_some());
        assert_eq!(h2.for_same_server().progs_game(), Game::Hexen2);
    }

    // Taking Hexen II's state out leaves any other game's where it was.
    #[test]
    fn only_hexen2_state_is_taken() {
        let mut state = Client::quake_world(MissionPacks::Standard, 0, 0)
            .game_state()
            .clone();
        assert!(state.take_hexen2().is_none());
        assert!(matches!(state, GameState::QuakeWorld(_)));
        let mut state = Client::hexen2(Hexen2Edition::Registered, MissionPack::Absent)
            .game_state()
            .clone();
        let taken = state.take_hexen2().unwrap();
        assert!(matches!(state, GameState::Quake));
        state = GameState::Hexen2(taken);
        assert!(state.hexen2_mut().is_some());
    }
}

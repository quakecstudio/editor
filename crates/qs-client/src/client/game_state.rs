// SPDX-License-Identifier: GPL-3.0-or-later

//! The state a client keeps for its game alone (ADR-0033): none for Quake, QuakeWorld's
//! (QW-14) or Hexen II's (H2-18), fixed when the client is made.

use super::{Hexen2, QuakeWorld};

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

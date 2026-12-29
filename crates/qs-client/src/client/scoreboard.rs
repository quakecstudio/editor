// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! The players and their frags (CLIENT-1.4).

use crate::client::Client;
use crate::client::error::ParseError;
use crate::client::game_state::GameState;

/// One scoreboard entry, `scoreboard_t` (CLIENT-1.4).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Score {
    /// The player's name.
    pub name: Vec<u8>,
    /// The frags.
    pub frags: i32,
    /// The colours byte: shirt high, trousers low (CLIENT-1.6).
    pub colors: i32,
}

/// One player's row of the frags list (AGPLAY-2.18).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Standing {
    /// The player's name.
    pub name: Vec<u8>,
    /// The frags.
    pub frags: i32,
    /// Whose row it is.
    pub whose: Whose,
}

/// Whose row of the frags list, which the bar brackets for the player's own (HUD-1.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whose {
    /// The client's own player's.
    Own,
    /// Another player's.
    Another,
}

impl Client {
    /// The scoreboard.
    #[must_use]
    pub fn scores(&self) -> &[Score] {
        &self.level.scores
    }

    /// The frags list the player's screen shows (AGPLAY-2.18): each player with a name, most
    /// frags first, ties in slot order (HUD-1.5, QW-16.5), a QuakeWorld spectator not among
    /// them; empty in a game of one, where no frags are drawn.
    #[must_use]
    pub fn standings(&self) -> Vec<Standing> {
        let (own, scores) = match &self.state {
            GameState::QuakeWorld(qw) => {
                (Some(qw.playernum().index()), qw.playing(&self.level.scores))
            }
            GameState::Quake | GameState::Hexen2(_) if self.level.maxclients > 1 => (
                self.level.viewentity.checked_sub(1),
                self.level.scores.clone(),
            ),
            GameState::Quake | GameState::Hexen2(_) => (None, Vec::new()),
        };
        crate::sort_frags(&scores)
            .into_iter()
            .filter_map(|slot| {
                let score = scores.get(slot)?;
                Some(Standing {
                    name: score.name.clone(),
                    frags: score.frags,
                    whose: if own == Some(slot) {
                        Whose::Own
                    } else {
                        Whose::Another
                    },
                })
            })
            .collect()
    }

    pub(super) fn score_mut(&mut self, i: i32) -> Result<&mut Score, ParseError> {
        usize::try_from(i)
            .ok()
            .filter(|&i| i < self.level.maxclients)
            .and_then(|i| self.level.scores.get_mut(i))
            .ok_or(ParseError::Scoreboard(i))
    }
}

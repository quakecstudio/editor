// SPDX-License-Identifier: GPL-3.0-or-later

//! What a Play plays (L-86, ADR-0031): single player, coop or deathmatch, the players on this
//! machine, the bots and the skill (L-245), as `preview.play` and `map.play_from_here` take them and the preview
//! host's command line gives them. The model is Roblox Studio's local test, which starts a
//! server with a number of players and a window for each.

use qs_commands::{Command, Outcome};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{HasPreview, PreviewError};
use qs_sim::Skill;

pub use qs_sim::{MAX_LOCAL_PLAYERS, MAX_SCOREBOARD};

/// The kind of game a Play starts and a map is spawned for: the `coop` and `deathmatch`
/// settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum GameMode {
    /// One player and no bots, as the game has always played.
    #[default]
    Single,
    /// Coop: `coop` 1, the players on the same side against the map's monsters.
    Coop,
    /// Deathmatch: `deathmatch` 1, every player against every other.
    Deathmatch,
}

impl GameMode {
    /// Every game, single player first.
    pub const ALL: [Self; 3] = [Self::Single, Self::Coop, Self::Deathmatch];

    /// Whether it has room for other players and bots.
    #[must_use]
    pub const fn is_multiplayer(self) -> bool {
        match self {
            Self::Single => false,
            Self::Coop | Self::Deathmatch => true,
        }
    }

    /// The settings it sets.
    pub(crate) fn settings(self) -> Vec<(String, String)> {
        let set = |name: &str| vec![(name.to_owned(), "1".to_owned())];
        match self {
            Self::Single => Vec::new(),
            Self::Coop => set("coop"),
            Self::Deathmatch => set("deathmatch"),
        }
    }
}

/// What a Play plays: the game, the players on this machine, the bots and how well they play,
/// and the skill. The default is single player with no bots at the game's own skill.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GameOptions {
    /// Single player, coop or deathmatch; single player when absent.
    #[serde(default)]
    pub mode: GameMode,
    /// The players on this machine, 1 to 4; each after the first plays in a window of its own.
    /// One when absent.
    #[serde(default = "one_player")]
    pub players: u8,
    /// The bots brought in as the game starts, which play any mod through its own QuakeC
    /// (ADR-0031); none when absent. Players and bots are 16 at most.
    #[serde(default)]
    pub bots: u8,
    /// How well the bots play; the game's `skill` setting when absent.
    #[serde(default)]
    pub bot_skill: Option<Skill>,
    /// The skill the game starts at, set as the `skill` setting before the map spawns, so it
    /// decides the entities the map keeps (EDICT-8.4); the game's own `skill` setting when
    /// absent.
    #[serde(default)]
    pub skill: Option<Skill>,
}

const fn one_player() -> u8 {
    1
}

impl Default for GameOptions {
    fn default() -> Self {
        Self {
            mode: GameMode::Single,
            players: one_player(),
            bots: 0,
            bot_skill: None,
            skill: None,
        }
    }
}

/// Why a Play's options do not make a game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameOptionsError {
    /// Single player has one player and no bots.
    SinglePlayerAlone,
    /// The players on this machine are 1 to [`MAX_LOCAL_PLAYERS`].
    Players(u8),
    /// Players and bots together are [`MAX_SCOREBOARD`] at most.
    Clients(usize),
}

impl core::fmt::Display for GameOptionsError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::SinglePlayerAlone => f.write_str(
                "single player has one player and no bots: choose coop or deathmatch to play \
                 with others",
            ),
            Self::Players(n) => write!(
                f,
                "{n} players on this machine: a game has 1 to {MAX_LOCAL_PLAYERS}"
            ),
            Self::Clients(n) => write!(
                f,
                "{n} players and bots: a game has {MAX_SCOREBOARD} at most"
            ),
        }
    }
}

impl std::error::Error for GameOptionsError {}

impl GameOptions {
    /// The preview host's command line for these options: `--skill` when a skill is given;
    /// for coop and deathmatch `-listen` with room for every player and bot and at least 8
    /// slots, then `--rules coop`, `--players`, `--bots` and `--bot-skill` as they apply.
    ///
    /// # Errors
    ///
    /// [`GameOptionsError`] when the options do not make a game.
    pub fn host_words(self) -> Result<Vec<String>, GameOptionsError> {
        if !(1..=MAX_LOCAL_PLAYERS).contains(&self.players) {
            return Err(GameOptionsError::Players(self.players));
        }
        let clients = usize::from(self.players).saturating_add(usize::from(self.bots));
        if clients > MAX_SCOREBOARD {
            return Err(GameOptionsError::Clients(clients));
        }
        let mut words = Vec::new();
        if let Some(skill) = self.skill {
            words.extend(["--skill".to_owned(), skill.setting().to_owned()]);
        }
        if !self.mode.is_multiplayer() {
            return if clients > 1 {
                Err(GameOptionsError::SinglePlayerAlone)
            } else {
                Ok(words)
            };
        }
        let slots = i32::try_from(clients)
            .unwrap_or(qs_sim::LISTEN_SLOTS)
            .max(qs_sim::LISTEN_SLOTS);
        words.extend(["-listen".to_owned(), slots.to_string()]);
        if self.mode == GameMode::Coop {
            words.extend(["--rules".to_owned(), "coop".to_owned()]);
        }
        if self.players > 1 {
            words.extend(["--players".to_owned(), self.players.to_string()]);
        }
        if self.bots > 0 {
            words.extend(["--bots".to_owned(), self.bots.to_string()]);
            if let Some(skill) = self.bot_skill {
                words.extend(["--bot-skill".to_owned(), skill.level().to_string()]);
            }
        }
        Ok(words)
    }
}

/// The id of `preview.set_game`.
pub const SET_GAME: &str = "preview.set_game";

/// The parameters of `preview.set_game`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetGameParams {
    /// The game: single player, coop or deathmatch, the players on this machine and the bots.
    pub game: GameOptions,
}

/// `preview.set_game`: the game Play and Play from here play when they are given none, and the
/// open map's issues are checked for (L-88); options that make no game are refused and the game
/// stays as it was.
pub(crate) struct SetGameCommand;

impl<C: HasPreview + 'static> Command<C> for SetGameCommand {
    const ID: &'static str = SET_GAME;
    const SUMMARY: &'static str = "Chooses the game Play and Play from here play when \
        given none: single player, coop or deathmatch, the players on this machine and the bots. \
        The map's issues check its player starts for it.";
    type Params = SetGameParams;
    type Output = GameOptions;
    type Error = PreviewError;

    fn run(
        &self,
        context: &mut C,
        SetGameParams { game }: SetGameParams,
    ) -> Result<Outcome<GameOptions, C>, PreviewError> {
        game.host_words().map_err(PreviewError::GameOptions)?;
        let (workbench, _) = context.workbench_and_preview();
        workbench.set_game(game);
        Ok(Outcome::outside_history(game))
    }
}

#[cfg(test)]
mod tests;

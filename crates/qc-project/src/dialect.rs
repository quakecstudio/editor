// SPDX-License-Identifier: GPL-3.0-or-later

//! The compiler a module is written for, and the engine it runs on.

use qc_preproc::FileRules;
use qc_progs::{Engine, Game, GameProfile, NotPlayed};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The QuakeC dialect a module is written in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Dialect {
    /// id's QuakeC, as id's `qcc` accepts it.
    Vanilla,
    /// FTEQCC's QuakeC.
    Fteqcc,
    /// GMQCC's QuakeC.
    Gmqcc,
    /// PreQCC's QuakeC, which Team Fortress 2.5 and 2.82 are written in. It is compiled from a
    /// `PREPROGS.SRC`.
    Preqcc,
}

impl Dialect {
    /// Every dialect, in the order the editor offers them.
    pub const ALL: [Self; 4] = [Self::Vanilla, Self::Fteqcc, Self::Gmqcc, Self::Preqcc];

    /// What the editor calls it.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Vanilla => "id's QuakeC",
            Self::Fteqcc => "FTEQCC",
            Self::Gmqcc => "GMQCC",
            Self::Preqcc => "PreQCC",
        }
    }

    /// The dialect as `quakec.toml` writes it (PRJ-2.17).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Vanilla => "vanilla",
            Self::Fteqcc => "fteqcc",
            Self::Gmqcc => "gmqcc",
            Self::Preqcc => "preqcc",
        }
    }

    /// How a module of the dialect opens and reads its files: as DOS did for PreQCC, as the
    /// host does for the others (PRJ-7.1, PRJ-7.4).
    #[must_use]
    pub const fn file_rules(self) -> FileRules {
        match self {
            Self::Preqcc => FileRules::Dos,
            Self::Vanilla | Self::Fteqcc | Self::Gmqcc => FileRules::Host,
        }
    }
}

impl From<qc_lexer::Dialect> for Dialect {
    /// The project dialect that is read in this lexer dialect: PreQCC, which is read as
    /// FTEQCC's, is never one.
    fn from(dialect: qc_lexer::Dialect) -> Self {
        match dialect {
            qc_lexer::Dialect::Vanilla => Self::Vanilla,
            qc_lexer::Dialect::Fteqcc => Self::Fteqcc,
            qc_lexer::Dialect::Gmqcc => Self::Gmqcc,
        }
    }
}

impl From<Dialect> for qc_lexer::Dialect {
    /// The lexer and parser dialect this project dialect selects. The names match one for
    /// one; the two types are separate only so this crate can deserialise it from a project
    /// file without the lexer depending on `serde`.
    fn from(dialect: Dialect) -> Self {
        match dialect {
            Dialect::Vanilla => Self::Vanilla,
            Dialect::Fteqcc | Dialect::Preqcc => Self::Fteqcc,
            Dialect::Gmqcc => Self::Gmqcc,
        }
    }
}

/// The engine a module is built for (PRJ-2.9).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    /// id's engine, which the preview host follows.
    Quake,
    /// QuakeSpasm, written `quakespasm`.
    QuakeSpasm,
    /// Ironwail.
    Ironwail,
    /// vkQuake, written `vkquake`.
    VkQuake,
    /// The 2021 KEX rerelease engine, a compile target only (ENG-8).
    Rerelease,
    /// FTE.
    Fte,
    /// `DarkPlaces`.
    Dp,
}

impl Target {
    /// Every target, in the order PRJ-2.9 lists them.
    pub const ALL: [Self; 7] = [
        Self::Quake,
        Self::QuakeSpasm,
        Self::Ironwail,
        Self::VkQuake,
        Self::Rerelease,
        Self::Fte,
        Self::Dp,
    ];

    /// The engine it names (ENGT-3.5, ENGT-3.6).
    #[must_use]
    pub const fn engine(self) -> Engine {
        match self {
            Self::Quake => Engine::Vanilla,
            Self::QuakeSpasm => Engine::QuakeSpasm,
            Self::Ironwail => Engine::Ironwail,
            Self::VkQuake => Engine::VkQuake,
            Self::Rerelease => Engine::Kex,
            Self::Fte => Engine::Fteqw,
            Self::Dp => Engine::DarkPlaces,
        }
    }

    /// What a module of `game` for this target is checked, built and run as (ENGT-3.17): the
    /// game on the target's engine, or on its own when the target's does not play it.
    #[must_use]
    pub fn profile(self, game: Game) -> GameProfile {
        GameProfile::new(game, self.engine()).unwrap_or_else(|_| GameProfile::own(game))
    }

    /// Why a module of `game` for this target runs on another engine, if it does (ENGT-3.19).
    /// `quake` is the target of a project that names none, so it asks for the game's own engine.
    #[must_use]
    pub const fn not_played(self, game: Game) -> Option<NotPlayed> {
        match self {
            Self::Quake => None,
            Self::QuakeSpasm
            | Self::Ironwail
            | Self::VkQuake
            | Self::Rerelease
            | Self::Fte
            | Self::Dp => match GameProfile::new(game, self.engine()) {
                Ok(_) => None,
                Err(why) => Some(why),
            },
        }
    }
}

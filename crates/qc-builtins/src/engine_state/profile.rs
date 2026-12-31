// SPDX-License-Identifier: GPL-3.0-or-later

//! Which engine's builtins a program calls.

use qc_progs::{Engine, Game, GameProfile};

/// Whose builtin table the dispatch follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuiltinSet {
    /// id's `pr_builtin` (BUILTIN-5).
    Id,
    /// id's, with vkQuake's extensions over it: every builtin number reaches the dispatch
    /// (BUILTIN-18.1).
    VkQuake,
    /// QuakeWorld's (QW-3.2).
    QuakeWorld,
    /// Hexen II's (H2-4.1).
    Hexen2,
}

impl From<GameProfile> for BuiltinSet {
    /// The game's own set for FTEQW, whose builtins past those are not answered yet.
    fn from(profile: GameProfile) -> Self {
        match profile.engine() {
            Engine::VkQuake => Self::VkQuake,
            Engine::Vanilla
            | Engine::QuakeSpasm
            | Engine::Ironwail
            | Engine::Fteqw
            | Engine::DarkPlaces
            | Engine::Kex
            | Engine::QuakeWorld
            | Engine::Hexen2 => match profile.game() {
                Game::Quake => Self::Id,
                Game::QuakeWorld => Self::QuakeWorld,
                Game::Hexen2 => Self::Hexen2,
            },
        }
    }
}

/// What a builtin number the profile's dispatch does not implement does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Unimplemented {
    /// The engine's error: `PF_Fixme` (BUILTIN-1.2, BUILTIN-18.2).
    #[default]
    Error,
    /// Nothing, returning 0: the compiler differential's choice, so a function a mod compiles
    /// for another engine runs to its end in both progs (DIFF-12.26).
    ReturnsZero,
}

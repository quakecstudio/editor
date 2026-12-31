// SPDX-License-Identifier: GPL-3.0-or-later

//! The engines a project can be for (ENGT-3.14): the one list of them, which every crate reads.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

// ENGT-3.14, and ENGT-3.13 for the ids. The descriptions below are read in the app, so they cite
// nothing. `GameProfile` is a game with the engine that plays it.
/// An engine a project can target, written by its id. An engine is not a game: FTEQW plays Quake,
/// QuakeWorld and Hexen II.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Engine {
    /// id's engine.
    Vanilla,
    /// QuakeSpasm.
    QuakeSpasm,
    /// Ironwail.
    Ironwail,
    /// vkQuake.
    VkQuake,
    /// FTEQW.
    Fteqw,
    /// `DarkPlaces`.
    DarkPlaces,
    /// The 2021 KEX rerelease engine.
    Kex,
    /// id's QuakeWorld server, `qwsv`.
    QuakeWorld,
    /// Hexen II's engine, as uHexen2 builds it.
    Hexen2,
}

impl Engine {
    /// Every engine, in the order of ENGT-3.14.
    pub const ALL: [Self; 9] = [
        Self::Vanilla,
        Self::QuakeSpasm,
        Self::Ironwail,
        Self::VkQuake,
        Self::Fteqw,
        Self::DarkPlaces,
        Self::Kex,
        Self::QuakeWorld,
        Self::Hexen2,
    ];

    /// The display name, such as `Ironwail` (ENGT-3.13).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Vanilla => "Vanilla",
            Self::QuakeSpasm => "QuakeSpasm",
            Self::Ironwail => "Ironwail",
            Self::VkQuake => "vkQuake",
            Self::Fteqw => "FTEQW",
            Self::DarkPlaces => "DarkPlaces",
            Self::Kex => "KEX",
            Self::QuakeWorld => "QuakeWorld",
            Self::Hexen2 => "Hexen II",
        }
    }

    /// The id, such as `ironwail` (ENGT-3.13), which `project.info` answers and the preview
    /// host's `--engine` takes.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Vanilla => "vanilla",
            Self::QuakeSpasm => "quakespasm",
            Self::Ironwail => "ironwail",
            Self::VkQuake => "vkquake",
            Self::Fteqw => "fteqw",
            Self::DarkPlaces => "darkplaces",
            Self::Kex => "kex",
            Self::QuakeWorld => "quakeworld",
            Self::Hexen2 => "hexen2",
        }
    }

    /// The engine with the id `id`, if any (ENGT-3.13).
    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|engine| engine.id() == id)
    }
}

#[cfg(test)]
mod tests;

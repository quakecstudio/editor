// SPDX-License-Identifier: GPL-3.0-or-later

//! The game's skill, from easy to nightmare (BOT-1.4).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What `from_setting` adds before it rounds down, to round to the nearest.
const ROUND_HALF: f32 = 0.5;
/// The highest skill's number.
const NIGHTMARE_LEVEL: u8 = 3;

/// A skill, from 0 (easy) to 3 (nightmare). It decides which entities a map keeps and how well a
/// bot plays.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Skill {
    /// 0.
    Easy,
    /// 1, the game's own default.
    #[default]
    Normal,
    /// 2.
    Hard,
    /// 3.
    Nightmare,
}

impl Skill {
    /// Every skill, from the easiest.
    pub const ALL: [Self; 4] = [Self::Easy, Self::Normal, Self::Hard, Self::Nightmare];

    /// The skill a number names (BOT-1.4): rounded to the nearest whole number and kept to 0
    /// to 3, as the server reads the `skill` setting (DIFF-3.2).
    #[must_use]
    pub fn from_setting(value: f32) -> Self {
        let rounded = (value + ROUND_HALF).floor();
        Self::ALL
            .into_iter()
            .rev()
            .find(|skill| rounded >= f32::from(skill.level()))
            .unwrap_or(Self::Easy)
    }

    /// The value of the `skill` setting.
    #[must_use]
    pub const fn setting(self) -> &'static str {
        match self {
            Self::Easy => "0",
            Self::Normal => "1",
            Self::Hard => "2",
            Self::Nightmare => "3",
        }
    }

    /// The skill's number, 0 to 3.
    #[must_use]
    pub const fn level(self) -> u8 {
        match self {
            Self::Easy => 0,
            Self::Normal => 1,
            Self::Hard => 2,
            Self::Nightmare => NIGHTMARE_LEVEL,
        }
    }
}

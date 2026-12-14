// SPDX-License-Identifier: GPL-3.0-or-later

//! What the bridge's `input` asks of the player (`docs/spec/agent-play.md`, AGPLAY-1.2 to
//! AGPLAY-1.4): one definition for the host, which runs it, and the IDE, which sends it.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The most host frames one `advance` runs (AGPLAY-1.5, `AGPLAY_MOST_FRAMES`): ten seconds of
/// 1/72.
pub const MOST_ADVANCE_FRAMES: u32 = 720;

/// A button the player holds (AGPLAY-1.2), named as its `+` and `-` commands name it.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum PlayerButton {
    /// `+forward`.
    Forward,
    /// `+back`.
    Back,
    /// `+moveleft`, a step to the left.
    MoveLeft,
    /// `+moveright`.
    MoveRight,
    /// `+moveup`, up in water.
    MoveUp,
    /// `+movedown`.
    MoveDown,
    /// `+jump`.
    Jump,
    /// `+attack`, firing the weapon.
    Attack,
    /// `+use`.
    Use,
    /// `+speed`, running.
    Speed,
    /// Hexen II's `+crouch` (H2-17.7).
    Crouch,
}

impl PlayerButton {
    /// The word after its `+` and `-` commands, as `input` names it.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Forward => "forward",
            Self::Back => "back",
            Self::MoveLeft => "moveleft",
            Self::MoveRight => "moveright",
            Self::MoveUp => "moveup",
            Self::MoveDown => "movedown",
            Self::Jump => "jump",
            Self::Attack => "attack",
            Self::Use => "use",
            Self::Speed => "speed",
            Self::Crouch => "crouch",
        }
    }
}

/// How the player's view turns before the next move (AGPLAY-1.3), pitch then yaw in degrees.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ViewTurn {
    /// By so much from where it looks.
    By([f32; 2]),
    /// To these angles.
    To([f32; 2]),
}

impl ViewTurn {
    /// The view's pitch and yaw after the turn from `angles`.
    #[must_use]
    pub fn applied(self, [pitch, yaw]: [f32; 2]) -> [f32; 2] {
        match self {
            Self::By([by_pitch, by_yaw]) => [pitch + by_pitch, yaw + by_yaw],
            Self::To(angles) => angles,
        }
    }
}

/// Hexen II's inventory keys (AGPLAY-1.4, H2-23.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum InventoryKey {
    /// `invleft`.
    Left,
    /// `invright`.
    Right,
    /// `invuse`.
    Use,
}

impl InventoryKey {
    /// The console command its key runs.
    #[must_use]
    pub const fn command(self) -> &'static str {
        match self {
            Self::Left => "invleft",
            Self::Right => "invright",
            Self::Use => "invuse",
        }
    }
}

/// The parameters of `input` (AGPLAY-1.2 to AGPLAY-1.4); each part absent asks nothing.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlayerInput {
    /// The buttons held from now on, every other let go.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub buttons: Option<Vec<PlayerButton>>,
    /// The view's turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<ViewTurn>,
    /// An impulse, from 1 to 255.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub impulse: Option<u8>,
    /// Hexen II's inventory key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inventory: Option<InventoryKey>,
}

#[cfg(test)]
mod tests;

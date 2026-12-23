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

/// The most conditions one `advance` waits on (AGPLAY-3.1, `AGPLAY_MOST_CONDITIONS`).
pub const MOST_CONDITIONS: usize = 16;

/// A place in the level: what `near` measures the player's distance to (AGPLAY-3.4) and
/// `goto` walks to (AGPLAY-4.17).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Place {
    /// A point in the map.
    Point {
        /// Its place.
        point: [f32; 3],
    },
    /// An edict: its box, `absmin` to `absmax`, for `near`; where a player stands on it for
    /// `goto` (AGPLAY-4.31).
    Edict {
        /// Its number.
        edict: usize,
    },
}

/// Whether a walk's route may go through slime and lava (AGPLAY-4.29): `goto`'s `wading`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Wading {
    /// Through them where no dry way is shorter by far, as a bot goes.
    #[default]
    Through,
    /// Keeping out of them: a place only through them has no route.
    Dry,
}

/// How closely the digest's view lists the places in sight (AGPLAY-5.9): `state`'s `look`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Look {
    /// A place to each cube of 128 units, to explore a level by.
    #[default]
    Wide,
    /// A place to each cube of 32 units, to search a room for what a wide look passes over.
    Close,
}

/// What a walk does about the foes it meets (AGPLAY-4.24): `goto`'s `foes`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Foes {
    /// Ends as one comes into sight or is heard, and at damage.
    #[default]
    Stop,
    /// Runs on past them, and through damage.
    Pass,
}

/// The value `field` waits for a field to hold (AGPLAY-3.4).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum FieldValue {
    /// A float's value, or an entity's number.
    Number(f64),
    /// A vector's.
    Vector([f64; 3]),
    /// A string's text, or the name of a function or a field.
    Text(String),
}

/// A condition that ends an `advance` on the frame it first holds (AGPLAY-3.1 to AGPLAY-3.4),
/// named by its `on`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "on", rename_all = "snake_case")]
pub enum Until {
    /// The player is dead: the digest's `dead`.
    Death,
    /// The player's client read a `svc_damage`.
    Damage,
    /// The player heard a sound start from a foe (AGPLAY-3.11).
    Sound,
    /// A level was loaded.
    LevelChange,
    /// A level's end or the game's shows: the digest's `intermission` or `finale`.
    LevelEnd,
    /// The player is within `distance` of a point or an edict's box.
    Near {
        /// What the distance is measured to.
        #[serde(flatten)]
        to: Place,
        /// The distance, in map units, from 0 up.
        distance: f32,
    },
    /// An edict is not in use.
    Removed {
        /// Its number.
        edict: usize,
    },
    /// An edict in use has a field holding a value.
    Field {
        /// Its number.
        edict: usize,
        /// The field's name.
        field: String,
        /// The value.
        value: FieldValue,
    },
}

impl Until {
    /// Its `on`, which an `advance` it ends answers as its `end` (AGPLAY-3.2).
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Death => "death",
            Self::Damage => "damage",
            Self::Sound => "sound",
            Self::LevelChange => "level_change",
            Self::LevelEnd => "level_end",
            Self::Near { .. } => "near",
            Self::Removed { .. } => "removed",
            Self::Field { .. } => "field",
        }
    }

    /// Why it cannot be waited on (AGPLAY-3.1, AGPLAY-3.4): a distance that is not a number
    /// from 0 up, or a point that is not finite, as a number past `f32`'s range reads; a
    /// field's value is an `f64`, which JSON's numbers always fit.
    ///
    /// # Errors
    ///
    /// The [`UntilError`] of the member that is wrong.
    pub fn check(&self) -> Result<(), UntilError> {
        match self {
            Self::Near { distance, .. } if !(distance.is_finite() && *distance >= 0.0) => {
                Err(UntilError::Distance)
            }
            Self::Near {
                to: Place::Point { point },
                ..
            } if !point.iter().all(|axis| axis.is_finite()) => Err(UntilError::Point),
            Self::Death
            | Self::Damage
            | Self::Sound
            | Self::LevelChange
            | Self::LevelEnd
            | Self::Near { .. }
            | Self::Removed { .. }
            | Self::Field { .. } => Ok(()),
        }
    }

    /// The conditions `until` lists (AGPLAY-3.1): 1 to [`MOST_CONDITIONS`] of them, each one
    /// that can be waited on.
    ///
    /// # Errors
    ///
    /// The [`UntilError`] saying why `until` is not such a list.
    pub fn list(until: &serde_json::Value) -> Result<Vec<Self>, UntilError> {
        let list: Vec<Self> = serde_json::from_value(until.clone())
            .map_err(|error| UntilError::Unreadable(error.to_string()))?;
        if !(1..=MOST_CONDITIONS).contains(&list.len()) {
            return Err(UntilError::Count);
        }
        for condition in &list {
            condition.check()?;
        }
        Ok(list)
    }
}

/// Why an `until` cannot be waited on (AGPLAY-3.1, AGPLAY-3.4); its text is said to the agent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UntilError {
    /// It is not a list of conditions, or a condition does not read: serde's reason.
    Unreadable(String),
    /// It lists none, or more than [`MOST_CONDITIONS`].
    Count,
    /// A `near`'s distance is not a number from 0 up.
    Distance,
    /// A `near`'s point is not three finite numbers.
    Point,
}

impl std::fmt::Display for UntilError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unreadable(why) => write!(f, "until does not read: {why}"),
            Self::Count => write!(f, "until lists 1 to {MOST_CONDITIONS} conditions"),
            Self::Distance => f.write_str("near's distance is a number from 0 up"),
            Self::Point => f.write_str("near's point is three finite numbers"),
        }
    }
}

impl std::error::Error for UntilError {}

#[cfg(test)]
mod tests;

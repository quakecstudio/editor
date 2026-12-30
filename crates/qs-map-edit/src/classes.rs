// SPDX-License-Identifier: GPL-3.0-or-later

//! An entity class as the map editor shows it: its keys, typed, and its spawnflags. The
//! project a map belongs to says what its classes are (`MapProject`).

use qs_units::{Bounds, Vec3};
use schemars::JsonSchema;

use crate::GameFileKind;
use serde::{Deserialize, Serialize};

use crate::solid::PlayerBox;

/// One entity class.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ClassInfo {
    /// The classname, its spawn function's name.
    pub name: String,
    /// Whether a `/*QUAKED*/` comment documents it ("documented") or only the engine calls
    /// it ("unreferenced").
    pub found: String,
    /// "point" or "brush".
    pub shape: String,
    /// Its colour, each component 0 to 1.
    pub color: Option<[f32; 3]>,
    /// Its box, the smallest corner first.
    pub size: Option<Bounds>,
    /// Its model.
    pub model: Option<String>,
    /// How far its spawn function moves its origin from the map's, when it does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shift: Option<Vec3>,
    /// Whether its entity stays in the world or its spawn function makes it static (START-4.4).
    #[serde(default)]
    pub placement: Placement,
    /// Its comment's text, by line.
    pub doc: Vec<String>,
    /// The keys it reads.
    pub keys: Vec<KeyInfo>,
    /// Its spawnflags, by value.
    pub spawnflags: Vec<FlagInfo>,
}

/// What of a class's entity is in the world once spawned, and so must be out of solid.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Placement {
    /// It stays, and is moved, touched and collided with.
    #[default]
    Live,
    /// Its spawn function makes it static, which frees it from the world (BUILTIN-12.8,
    /// START-4.4).
    Static,
    /// It moves as a point, as Hexen II's items do, so its origin alone can be stuck (START-4.8).
    Point,
    /// It marks where a player arrives, as `info_teleport_destination` does, so there must be room
    /// for the player (START-4.5).
    Arrival(PlayerBox),
}

/// What [`ClassInfo::shape`] says of a brush class.
const BRUSH_SHAPE: &str = "brush";

impl ClassInfo {
    /// Whether the class is a brush class, made of the brushes of its entity (L-226).
    #[must_use]
    pub fn is_brush(&self) -> bool {
        self.shape == BRUSH_SHAPE
    }

    /// What is wrong with an entity of this class that has no brush, when it is a brush class:
    /// nothing can touch it and it is not drawn (L-226).
    #[must_use]
    pub fn no_brush(&self) -> Option<String> {
        self.is_brush().then(|| {
            format!(
                "{} is a brush class, and this entity has no brush: nothing touches or sees it; \
                 make it of brushes with map.make_brush_entity",
                self.name
            )
        })
    }
}

/// A key a class reads.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct KeyInfo {
    /// The key, a field's name.
    pub name: String,
    /// Its type: float, vector, string, entity, function or other.
    pub ty: String,
    /// The value the class gives it when the map does not.
    pub default: Option<String>,
    /// What the class's comment says of it, when it says anything.
    pub comment: Option<String>,
    /// The values the class's comment numbers for it, in its order.
    #[serde(default)]
    pub choices: Vec<KeyChoice>,
    /// The kind of file its value names, when the code passes it to a builtin that loads one
    /// (MAP-8.11).
    #[serde(default)]
    pub file: Option<GameFileKind>,
}

/// A value a class's comment numbers for a key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct KeyChoice {
    /// The value, as the map writes it.
    pub value: String,
    /// What the comment calls it.
    pub name: String,
}

/// A spawnflag.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FlagInfo {
    /// Its value.
    pub value: u32,
    /// Its name, when the code or the comment gives one.
    pub name: Option<String>,
}

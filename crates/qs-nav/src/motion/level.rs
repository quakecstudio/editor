// SPDX-License-Identifier: GPL-3.0-or-later

//! The game that a player is in, at one moment.

use qc_progs::Progs;
use qs_sim::{ClientId, World};

use crate::motion::player::Player;
use crate::moving::edicts::Edicts;
use crate::moving::rests::MovingEntities;
use crate::moving::scene::Scene;
use crate::reachability::level_map::LevelMap;

/// The game that a player is in, at one moment.
#[derive(Clone, Copy)]
pub struct Level<'a> {
    /// The level's areas, and the moves between them.
    pub map: &'a LevelMap,
    /// The server's world.
    pub world: &'a World,
    /// The game's progs.
    pub progs: &'a Progs<'a>,
    /// The slot of the player.
    pub id: ClientId,
}

impl<'a> Level<'a> {
    /// How the player moves now, `None` when nobody is in the slot.
    #[must_use]
    pub fn player(&self) -> Option<Player> {
        Player::of(self.world, self.progs, self.id)
    }

    /// The game with `entities`, what the player knows of the moving entities.
    pub(crate) fn scene(self, entities: &'a MovingEntities) -> Scene<'a> {
        Scene {
            areas: &self.map.areas,
            entities,
            world: self.world,
            progs: self.progs,
            id: self.id,
        }
    }

    /// The fields of the game's edicts.
    pub(crate) const fn edicts(&self) -> Edicts<'a> {
        Edicts::of(self.world, self.progs)
    }
}

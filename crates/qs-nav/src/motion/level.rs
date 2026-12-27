// SPDX-License-Identifier: GPL-3.0-or-later

//! The level that a player is in, as the game has it at one moment.

use qc_progs::Progs;
use qs_sim::{ClientId, World};

use crate::motion::player::Player;
use crate::moves::level_map::LevelMap;
use crate::moving::edicts::Edicts;
use crate::moving::rests::MovingThings;
use crate::moving::scene::Scene;

/// The level that a player is in, as the game has it at one moment.
#[derive(Clone, Copy)]
pub struct Level<'a> {
    /// Its areas and the moves between them.
    pub map: &'a LevelMap,
    /// The game that runs it.
    pub world: &'a World,
    /// The game's progs.
    pub progs: &'a Progs<'a>,
    /// The player's slot.
    pub id: ClientId,
}

impl<'a> Level<'a> {
    /// The player, `None` when its slot has none.
    #[must_use]
    pub fn player(&self) -> Option<Player> {
        Player::of(self.world, self.progs, self.id)
    }

    /// The game with what a player knows of its things.
    pub(crate) fn scene(self, things: &'a MovingThings) -> Scene<'a> {
        Scene {
            areas: &self.map.areas,
            things,
            world: self.world,
            progs: self.progs,
        }
    }

    /// The fields of the game's edicts.
    pub(crate) const fn edicts(&self) -> Edicts<'a> {
        Edicts::of(self.world, self.progs)
    }
}

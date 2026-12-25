// SPDX-License-Identifier: GPL-3.0-or-later

//! The level that a player is in, as the game has it at one moment.

use qc_progs::Progs;
use qs_sim::{ClientId, World};

use crate::areas::Areas;
use crate::edicts::Edicts;
use crate::player::Player;
use crate::scene::Scene;
use crate::stops::MovingThings;

/// The level that a player is in, as the game has it at one moment.
#[derive(Clone, Copy)]
pub struct Level<'a> {
    /// The areas it is cut into.
    pub areas: &'a Areas,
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
            areas: self.areas,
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

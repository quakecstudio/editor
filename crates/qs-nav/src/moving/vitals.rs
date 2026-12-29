// SPDX-License-Identifier: GPL-3.0-or-later

//! Whether a player lives through a blow, as that of a crusher (NAV-4.16).
//!
//! Implements NAV-4.16.

use qs_sim::EdictNumber;

use crate::moving::edicts::Edicts;

/// What keeps a player alive: its health and its armour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Vitals {
    health: f32,
    /// How much of a blow the armour takes, `armortype`: 0.3 to 0.8.
    armor_share: f32,
    armor: f32,
}

impl Vitals {
    /// Of a player that nothing has hurt, without armour.
    #[cfg(test)]
    pub(crate) const UNHURT: Self = Self {
        health: 100.0,
        armor_share: 0.0,
        armor: 0.0,
    };

    /// Of the player `me`. `None` in a game without health.
    pub(crate) fn of(edicts: &Edicts<'_>, me: EdictNumber) -> Option<Self> {
        Some(Self {
            health: edicts.float(me, "health")?,
            armor_share: edicts.float(me, "armortype").unwrap_or(0.0),
            armor: edicts.float(me, "armorvalue").unwrap_or(0.0),
        })
    }

    /// Whether a blow of `damage` kills the player, as `T_Damage` of `combat.qc` has it (NAV-4.16).
    pub(crate) fn are_ended_by(self, damage: f32) -> bool {
        let saved = (self.armor_share * damage).ceil().min(self.armor);
        (damage - saved).ceil() >= self.health
    }
}

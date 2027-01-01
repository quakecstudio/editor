// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/protocol.h, TE_SPIKE, TEQW_QWGUNSHOT, TENQ_QWGUNSHOT, TEDP_SPARK
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_tent.c, CL_ParseTEnt

//! The numbers of the temporary entities, which its server writes and its client reads.

use qc_progs::Game;

/// An effect that a message shows once, `TE_*`, `TEQW_*`, `TENQ_*` and `TEDP_*`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TempEntity {
    Spike,
    SuperSpike,
    /// Shots with a count, `TEQW_QWGUNSHOT`.
    Gunshots,
    /// One shot, `TEQW_NQGUNSHOT`.
    Gunshot,
    /// An explosion with its sprite, `TEQW_QWEXPLOSION`.
    Explosion,
    /// One without, `TEQW_NQEXPLOSION`.
    PlainExplosion,
    TarExplosion,
    Lightning1,
    Lightning2,
    WizardSpike,
    KnightSpike,
    Lightning3,
    LavaSplash,
    Teleport,
    Blood,
    LightningBlood,
    Bullet,
    SuperBullet,
    NehahraExplosion,
    RailTrail,
    /// Nehahra's lightning, which has the name of a model before the beam.
    ModelBeam,
    Beam,
    ColoredExplosion,
    BloodSpray,
    Spark,
    BloodShower,
    LitExplosion,
    ParticleCube,
    Rain,
    Snow,
    GunshotQuad,
    SpikeQuad,
    SuperSpikeQuad,
    ExplosionQuad,
    SmallFlash,
    CustomFlash,
    FlameJet,
    PlasmaBurn,
    NexBeam,
    Smoke,
    BigExplosion,
    PlasmaHit,
}

/// The last of the numbers, `TEDP_TEI_PLASMAHIT`.
const LAST: u8 = 79;

impl TempEntity {
    /// The one that `number` is in the messages of `form` (FTENET-7.2).
    #[must_use]
    pub const fn of(number: u8, form: Game) -> Option<Self> {
        match form {
            Game::Quake | Game::Hexen2 => match number {
                2 => return Some(Self::Gunshot),
                3 => return Some(Self::PlainExplosion),
                12 => return Some(Self::ColoredExplosion),
                13 => return Some(Self::Beam),
                15 => return Some(Self::RailTrail),
                17 => return Some(Self::ModelBeam),
                20 => return Some(Self::Explosion),
                21 => return Some(Self::Gunshots),
                _ => {}
            },
            Game::QuakeWorld => {}
        }
        Some(match number {
            0 => Self::Spike,
            1 => Self::SuperSpike,
            2 => Self::Gunshots,
            3 => Self::Explosion,
            4 => Self::TarExplosion,
            5 => Self::Lightning1,
            6 => Self::Lightning2,
            7 => Self::WizardSpike,
            8 => Self::KnightSpike,
            9 => Self::Lightning3,
            10 => Self::LavaSplash,
            11 => Self::Teleport,
            12 => Self::Blood,
            13 => Self::LightningBlood,
            14 => Self::Bullet,
            15 => Self::SuperBullet,
            16 => Self::NehahraExplosion,
            17 => Self::RailTrail,
            18 => Self::Beam,
            19 => Self::ColoredExplosion,
            20 => Self::PlainExplosion,
            21 => Self::Gunshot,
            50 => Self::BloodSpray,
            51 => Self::Spark,
            52 => Self::BloodShower,
            53 => Self::LitExplosion,
            54 => Self::ParticleCube,
            55 => Self::Rain,
            56 => Self::Snow,
            57 => Self::GunshotQuad,
            58 => Self::SpikeQuad,
            59 => Self::SuperSpikeQuad,
            70 => Self::ExplosionQuad,
            72 => Self::SmallFlash,
            73 => Self::CustomFlash,
            74 => Self::FlameJet,
            75 => Self::PlasmaBurn,
            76 => Self::NexBeam,
            77 => Self::Smoke,
            78 => Self::BigExplosion,
            79 => Self::PlasmaHit,
            _ => return None,
        })
    }

    /// Its number in the messages of `form`, `None` when that form has none for it.
    pub(crate) fn number(self, form: Game) -> Option<u8> {
        (0..=LAST).find(|number| Self::of(*number, form) == Some(self))
    }
}

#[cfg(test)]
mod tests {
    use qc_progs::Game;

    use super::TempEntity;

    // spec FTENET-7.2: the numbers that are not the same in the two forms
    #[test]
    fn the_two_forms_number_some_differently() {
        for (kind, quake, quake_world) in [
            (TempEntity::Gunshot, Some(2), Some(21)),
            (TempEntity::Gunshots, Some(21), Some(2)),
            (TempEntity::PlainExplosion, Some(3), Some(20)),
            (TempEntity::Explosion, Some(20), Some(3)),
            (TempEntity::ColoredExplosion, Some(12), Some(19)),
            (TempEntity::Beam, Some(13), Some(18)),
            (TempEntity::RailTrail, Some(15), Some(17)),
            (TempEntity::Blood, None, Some(12)),
            (TempEntity::Spark, Some(51), Some(51)),
        ] {
            let numbers = [Game::Quake, Game::QuakeWorld].map(|form| kind.number(form));
            assert_eq!(numbers, [quake, quake_world], "{kind:?}");
        }
        assert_eq!(TempEntity::of(80, Game::Quake), None);
    }

    // spec FTENET-7.2: FTE's own numbers are the same in every form
    #[test]
    fn the_numbers_of_ftes_own() {
        for (kind, number) in [
            (TempEntity::NehahraExplosion, 16),
            (TempEntity::BloodSpray, 50),
            (TempEntity::Smoke, 77),
            (TempEntity::BigExplosion, 78),
            (TempEntity::NexBeam, 76),
            (TempEntity::PlasmaHit, 79),
        ] {
            for form in [Game::Quake, Game::QuakeWorld, Game::Hexen2] {
                assert_eq!(kind.number(form), Some(number), "{kind:?}");
            }
        }
        assert_eq!(TempEntity::ModelBeam.number(Game::Quake), Some(17));
        assert_eq!(TempEntity::Bullet.number(Game::Quake), Some(14));
        assert_eq!(TempEntity::SuperBullet.number(Game::QuakeWorld), Some(15));
    }
}

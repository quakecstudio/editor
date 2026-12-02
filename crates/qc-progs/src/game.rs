// SPDX-License-Identifier: GPL-3.0-or-later

//! The games whose engines load a `progs.dat`, each with its own file name and system
//! definitions (QW-1).

use crate::PROGS_HEADER_CRC;

/// The header CRC of QuakeWorld's `QW/server/progdefs.h`, `PROGHEADER_CRC` (QW-1.2).
pub const QW_PROGS_HEADER_CRC: i32 = 54730;

/// A game whose engine runs QuakeC: the program file it loads and the system definitions its
/// header CRC stands for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Game {
    /// id's Quake, `WinQuake/`.
    #[default]
    Quake,
    /// id's QuakeWorld, `QW/` (QW-1).
    QuakeWorld,
}

impl Game {
    /// Every game, Quake first.
    pub const ALL: [Self; 2] = [Self::Quake, Self::QuakeWorld];

    /// The header CRC its engine requires: 5927 for Quake (PROGS-3.2), 54730 for QuakeWorld
    /// (QW-1.2).
    #[must_use]
    pub const fn header_crc(self) -> i32 {
        match self {
            Self::Quake => PROGS_HEADER_CRC,
            Self::QuakeWorld => QW_PROGS_HEADER_CRC,
        }
    }

    /// The program files its server tries, in order, loading the first it finds: `progs.dat`
    /// for Quake, `qwprogs.dat` and then `progs.dat` for QuakeWorld (QW-1.1).
    #[must_use]
    pub const fn progs_files(self) -> &'static [&'static str] {
        match self {
            Self::Quake => &["progs.dat"],
            Self::QuakeWorld => &["qwprogs.dat", "progs.dat"],
        }
    }

    /// The game whose system definitions header CRC `crc` stands for, if any (PROGS-3.2,
    /// QW-1.2).
    #[must_use]
    pub fn of_header_crc(crc: i32) -> Option<Self> {
        Self::ALL.into_iter().find(|game| game.header_crc() == crc)
    }
}

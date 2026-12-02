// SPDX-License-Identifier: GPL-3.0-or-later

//! The games whose engines load a `progs.dat`, each with its own file name and system
//! definitions (QW-1).

use crate::PROGS_HEADER_CRC;
use crate::limits::{LIMIT_MAX_CLIENTS, LIMIT_MAX_EDICTS, LIMIT_NUM_BUILTINS};

/// The header CRC of QuakeWorld's `QW/server/progdefs.h`, `PROGHEADER_CRC` (QW-1.2).
pub const QW_PROGS_HEADER_CRC: i32 = 54730;

/// Edicts a QuakeWorld server has, `MAX_EDICTS` in `QW/client/bothdefs.h` (QW-2.1).
pub const QW_LIMIT_MAX_EDICTS: usize = 768;

/// Client slots a QuakeWorld server has, `MAX_CLIENTS` in `QW/client/protocol.h` (QW-2.1).
pub const QW_LIMIT_MAX_CLIENTS: usize = 32;

/// Entries in QuakeWorld's builtin table, `pr_numbuiltins` over `QW/server/pr_cmds.c`'s
/// `pr_builtin` (QW-3.1).
pub const QW_LIMIT_NUM_BUILTINS: u32 = 83;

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

    /// The edicts its server's array holds: 600 for Quake (LIMIT-6), 768 for QuakeWorld
    /// (QW-2.1).
    #[must_use]
    pub const fn max_edicts(self) -> usize {
        match self {
            Self::Quake => LIMIT_MAX_EDICTS,
            Self::QuakeWorld => QW_LIMIT_MAX_EDICTS,
        }
    }

    /// The most client slots its server has: 16 for Quake (EDICT-5.1), 32 for QuakeWorld,
    /// whose server always has them all (QW-2.1).
    #[must_use]
    pub const fn max_clients(self) -> usize {
        match self {
            Self::Quake => LIMIT_MAX_CLIENTS,
            Self::QuakeWorld => QW_LIMIT_MAX_CLIENTS,
        }
    }

    /// The client slots its server's edict array keeps after the world, for a server started
    /// with `maxclients`: those for Quake (EDICT-5.1), and always all 32 for QuakeWorld, whose
    /// `SV_SpawnServer` sets `sv.num_edicts = MAX_CLIENTS+1` whatever `maxclients` is (QW-2.1).
    #[must_use]
    pub const fn client_slots(self, maxclients: usize) -> usize {
        match self {
            Self::Quake => maxclients,
            Self::QuakeWorld => QW_LIMIT_MAX_CLIENTS,
        }
    }

    /// The entries in its engine's builtin table, which a builtin number must be below: 79 for
    /// Quake (LIMIT-5.1), 83 for QuakeWorld (QW-3.1).
    #[must_use]
    pub const fn num_builtins(self) -> u32 {
        match self {
            Self::Quake => LIMIT_NUM_BUILTINS,
            Self::QuakeWorld => QW_LIMIT_NUM_BUILTINS,
        }
    }

    /// The game whose system definitions header CRC `crc` stands for, if any (PROGS-3.2,
    /// QW-1.2).
    #[must_use]
    pub fn of_header_crc(crc: i32) -> Option<Self> {
        Self::ALL.into_iter().find(|game| game.header_crc() == crc)
    }
}

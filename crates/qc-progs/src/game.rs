// SPDX-License-Identifier: GPL-3.0-or-later

//! The games whose engines load a `progs.dat`, each with its own file name and system
//! definitions (QW-1, H2-1).

use crate::PROGS_HEADER_CRC;
use crate::limits::{
    LIMIT_MAX_CLIENTS, LIMIT_MAX_EDICTS, LIMIT_MAX_STACK_DEPTH, LIMIT_NUM_BUILTINS, LIMIT_RUNAWAY,
};
use crate::records::Header;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The header CRC of QuakeWorld's `QW/server/progdefs.h`, `PROGHEADER_CRC` (QW-1.2).
pub const QW_PROGS_HEADER_CRC: i32 = 54730;

/// Edicts a QuakeWorld server has, `MAX_EDICTS` in `QW/client/bothdefs.h` (QW-2.1).
pub const QW_LIMIT_MAX_EDICTS: usize = 768;

/// Client slots a QuakeWorld server has, `MAX_CLIENTS` in `QW/client/protocol.h` (QW-2.1).
pub const QW_LIMIT_MAX_CLIENTS: usize = 32;

/// Entries in QuakeWorld's builtin table, `pr_numbuiltins` over `QW/server/pr_cmds.c`'s
/// `pr_builtin` (QW-3.1).
pub const QW_LIMIT_NUM_BUILTINS: u32 = 83;

/// The header CRCs of Hexen II's `engine/hexen2/progdefs.h`, `PROGS_V103_CRC`,
/// `PROGS_V111_CRC` and `PROGS_V112_CRC` (H2-1.1).
pub const H2_PROGS_V103_CRC: i32 = 14046;
/// Hexen II 1.11's header CRC, `PROGS_V111_CRC` (H2-1.1).
pub const H2_PROGS_V111_CRC: i32 = 38488;
/// The mission pack's header CRC, `PROGS_V112_CRC` (H2-1.1).
pub const H2_PROGS_V112_CRC: i32 = 26905;

/// Entries in Hexen II's builtin table, `pr_numbuiltins` over `engine/h2shared/pr_cmds.c`'s
/// `pr_builtin` without `H2W` (H2-2.3).
pub const H2_LIMIT_NUM_BUILTINS: u32 = 114;

/// The call depth Hexen II's VM fails at, `MAX_STACK_DEPTH` in uHexen2's
/// `engine/h2shared/pr_exec.c`, "was 32" (H2-3.2).
pub const H2_LIMIT_MAX_STACK_DEPTH: usize = 64;

/// The runaway count of Hexen II's VM in [`Game::runaway`]'s terms: `++profile > 100000` fails
/// the 100001st statement of a run, where id's `!--runaway` fails the 100000th (H2-3.2).
pub const H2_LIMIT_RUNAWAY: u32 = 100_001;

/// The temporary edicts Hexen II keeps after its client slots, the default of the setting
/// `max_temp_edicts`, `cvar_t max_temp_edicts = {"max_temp_edicts", "30", CVAR_ARCHIVE};` in
/// uHexen2's `engine/h2shared/pr_edict.c` (H2-5.1).
pub const H2_MAX_TEMP_EDICTS: usize = 30;

/// One set of system definitions a header CRC names: the globals and fields an engine and its
/// QuakeC share.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Definitions {
    /// Quake's `WinQuake/progdefs.q1` (PROGS-3.2).
    Quake,
    /// QuakeWorld's `QW/server/progdefs.h` (QW-1.2).
    QuakeWorld,
    /// Hexen II 1.03's `globalvars_v103_t` (H2-1.1).
    Hexen2V103,
    /// Hexen II 1.11's `globalvars_v111_t` (H2-1.1).
    Hexen2V111,
    /// The mission pack's `globalvars_v112_t` (H2-1.1).
    Hexen2V112,
}

impl Definitions {
    /// Every set, Quake's first.
    pub const ALL: [Self; 5] = [
        Self::Quake,
        Self::QuakeWorld,
        Self::Hexen2V103,
        Self::Hexen2V111,
        Self::Hexen2V112,
    ];

    /// The header CRC that names it: 5927 for Quake (PROGS-3.2), 54730 for QuakeWorld (QW-1.2),
    /// 14046, 38488 and 26905 for Hexen II's (H2-1.1).
    #[must_use]
    pub const fn header_crc(self) -> i32 {
        match self {
            Self::Quake => PROGS_HEADER_CRC,
            Self::QuakeWorld => QW_PROGS_HEADER_CRC,
            Self::Hexen2V103 => H2_PROGS_V103_CRC,
            Self::Hexen2V111 => H2_PROGS_V111_CRC,
            Self::Hexen2V112 => H2_PROGS_V112_CRC,
        }
    }

    /// The game whose engine loads it.
    #[must_use]
    pub const fn game(self) -> Game {
        match self {
            Self::Quake => Game::Quake,
            Self::QuakeWorld => Game::QuakeWorld,
            Self::Hexen2V103 | Self::Hexen2V111 | Self::Hexen2V112 => Game::Hexen2,
        }
    }

    /// The set header CRC `crc` names, if any (PROGS-3.2, QW-1.2, H2-1.1).
    #[must_use]
    pub fn of_header_crc(crc: i32) -> Option<Self> {
        Self::ALL.into_iter().find(|defs| defs.header_crc() == crc)
    }
}

/// A game whose engine runs QuakeC: the program file it loads and the system definitions its
/// header CRC stands for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Game {
    /// id's Quake, `WinQuake/`.
    #[default]
    Quake,
    /// id's QuakeWorld.
    QuakeWorld,
    /// Raven's Hexen II.
    Hexen2,
}

impl Game {
    /// Every game, Quake first.
    pub const ALL: [Self; 3] = [Self::Quake, Self::QuakeWorld, Self::Hexen2];

    /// The name a project file and the preview host's `--definition` give it (PRJ-2.24,
    /// QW-1.2): `quake`, `quakeworld` or `hexen2`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Quake => "quake",
            Self::QuakeWorld => "quakeworld",
            Self::Hexen2 => "hexen2",
        }
    }

    /// Every game's [`Game::name`], Quake's first.
    pub const NAMES: [&'static str; 3] = [
        Self::Quake.name(),
        Self::QuakeWorld.name(),
        Self::Hexen2.name(),
    ];

    /// The game [`Game::name`] gives as `name`, if any.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|game| game.name() == name)
    }

    /// The game whose system definitions the program `bytes`' header CRC names (PROGS-3.2,
    /// QW-1.2, H2-1.1): what the program was built for; `None` for bytes too short for a
    /// header or a CRC no game's definitions have.
    #[must_use]
    pub fn of_program(bytes: &[u8]) -> Option<Self> {
        let header = Header::decode(bytes)?;
        Definitions::of_header_crc(header.crc).map(Definitions::game)
    }

    /// Its title, as a message names it: `Quake`, `QuakeWorld` or `Hexen II`.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Quake => "Quake",
            Self::QuakeWorld => "QuakeWorld",
            Self::Hexen2 => "Hexen II",
        }
    }

    /// The system definitions its engine loads, each named by its header CRC: Quake's
    /// (PROGS-3.2), QuakeWorld's (QW-1.2), or Hexen II's three (H2-1.1).
    #[must_use]
    pub const fn definitions(self) -> &'static [Definitions] {
        match self {
            Self::Quake => &[Definitions::Quake],
            Self::QuakeWorld => &[Definitions::QuakeWorld],
            Self::Hexen2 => &[
                Definitions::Hexen2V103,
                Definitions::Hexen2V111,
                Definitions::Hexen2V112,
            ],
        }
    }

    /// The system definitions header CRC `crc` names when its engine loads it, if any.
    #[must_use]
    pub fn definitions_of(self, crc: i32) -> Option<Definitions> {
        Definitions::of_header_crc(crc).filter(|defs| defs.game() == self)
    }

    /// The program files its server tries, in order, loading the first it finds: `progs.dat`
    /// for Quake and Hexen II (H2-2.4), `qwprogs.dat` and then `progs.dat` for QuakeWorld
    /// (QW-1.1).
    #[must_use]
    pub const fn progs_files(self) -> &'static [&'static str] {
        match self {
            Self::Quake | Self::Hexen2 => &["progs.dat"],
            Self::QuakeWorld => &["qwprogs.dat", "progs.dat"],
        }
    }

    /// The edicts its server's array holds: 600 for Quake (LIMIT-6) and Hexen II (H2-2.1), 768
    /// for QuakeWorld (QW-2.1).
    #[must_use]
    pub const fn max_edicts(self) -> usize {
        match self {
            Self::Quake | Self::Hexen2 => LIMIT_MAX_EDICTS,
            Self::QuakeWorld => QW_LIMIT_MAX_EDICTS,
        }
    }

    /// The most client slots its server has: 16 for Quake (EDICT-5.1) and Hexen II (H2-2.2),
    /// 32 for QuakeWorld, whose server always has them all (QW-2.1).
    #[must_use]
    pub const fn max_clients(self) -> usize {
        match self {
            Self::Quake | Self::Hexen2 => LIMIT_MAX_CLIENTS,
            Self::QuakeWorld => QW_LIMIT_MAX_CLIENTS,
        }
    }

    /// The client slots its server's edict array keeps after the world, for a server started
    /// with `maxclients`: those for Quake (EDICT-5.1) and Hexen II (H2-2.2), and always all 32
    /// for QuakeWorld, whose `SV_SpawnServer` sets `sv.num_edicts = MAX_CLIENTS+1` whatever
    /// `maxclients` is (QW-2.1).
    #[must_use]
    pub const fn client_slots(self, maxclients: usize) -> usize {
        match self {
            Self::Quake | Self::Hexen2 => maxclients,
            Self::QuakeWorld => QW_LIMIT_MAX_CLIENTS,
        }
    }

    /// The entries in its engine's builtin table, which a builtin number must be below: 79 for
    /// Quake (LIMIT-5.1), 83 for QuakeWorld (QW-3.1), 114 for Hexen II (H2-2.3).
    #[must_use]
    pub const fn num_builtins(self) -> u32 {
        match self {
            Self::Quake => LIMIT_NUM_BUILTINS,
            Self::QuakeWorld => QW_LIMIT_NUM_BUILTINS,
            Self::Hexen2 => H2_LIMIT_NUM_BUILTINS,
        }
    }

    /// The call depth its VM fails with `stack overflow` at: 32 for Quake and QuakeWorld
    /// (LIMIT-2.1), 64 for Hexen II (H2-3.2).
    #[must_use]
    pub const fn max_stack_depth(self) -> usize {
        match self {
            Self::Quake | Self::QuakeWorld => LIMIT_MAX_STACK_DEPTH,
            Self::Hexen2 => H2_LIMIT_MAX_STACK_DEPTH,
        }
    }

    /// The count a run's runaway counter starts from, the run failing at the statement that
    /// brings it to 0: id's 100000 for Quake and QuakeWorld (LIMIT-4.1), one more for Hexen II
    /// (H2-3.2).
    #[must_use]
    pub const fn runaway(self) -> u32 {
        match self {
            Self::Quake | Self::QuakeWorld => LIMIT_RUNAWAY,
            Self::Hexen2 => H2_LIMIT_RUNAWAY,
        }
    }

    /// The temporary edicts kept after the client slots, which `spawn` passes over: Hexen II's
    /// [`H2_MAX_TEMP_EDICTS`] (H2-5.1), none for Quake and QuakeWorld.
    #[must_use]
    pub const fn temp_edicts(self) -> usize {
        match self {
            Self::Quake | Self::QuakeWorld => 0,
            Self::Hexen2 => H2_MAX_TEMP_EDICTS,
        }
    }

    /// Whether its players choose a class with `playerclass`, a client command its server
    /// runs: Hexen II's only (H2-13.6).
    #[must_use]
    pub const fn has_player_classes(self) -> bool {
        match self {
            Self::Quake | Self::QuakeWorld => false,
            Self::Hexen2 => true,
        }
    }
}

/// Whose virtual machine runs a program, which says what the opcodes it holds do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum OpcodeSet {
    /// The program's own game's: id's 66 opcodes (VM-3.4), or Hexen II's 105 (H2-3.1).
    #[default]
    Game,
    /// FTEQW's 282, whatever the game (FTEVM-1.1).
    Fteqw,
}

impl OpcodeSet {
    /// The name the preview host's `--opcodes` gives it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Game => "game",
            Self::Fteqw => "fteqw",
        }
    }

    /// Every set's [`OpcodeSet::name`], the game's own first.
    pub const NAMES: [&'static str; 2] = [Self::Game.name(), Self::Fteqw.name()];

    /// The set [`OpcodeSet::name`] gives as `name`, if any.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        [Self::Game, Self::Fteqw]
            .into_iter()
            .find(|set| set.name() == name)
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "test code: a failed unwrap is a failed test"
    )]

    use serde_json::json;

    use super::Game;

    // No spec statement: L-269, the words the commands read and write a game as
    #[test]
    fn game_words() {
        let words = json!(["quake", "quakeworld", "hexen2"]);
        let values = [Game::Quake, Game::QuakeWorld, Game::Hexen2];
        assert_eq!(serde_json::to_value(values).unwrap(), words);
        assert_eq!(serde_json::from_value::<[Game; 3]>(words).unwrap(), values);
    }
}

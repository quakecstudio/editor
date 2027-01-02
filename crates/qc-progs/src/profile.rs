// SPDX-License-Identifier: GPL-3.0-or-later

//! A game with the engine that plays it (ENGT-3.16), and what the two decide together: how
//! many builtins there are, how long a run may go on, and how much each message and list holds.

use crate::limits::{
    LIMIT_MAX_DATAGRAM, LIMIT_MAX_MODELS, LIMIT_MAX_SOUNDS, LIMIT_NUM_BUILTINS, LIMIT_RUNAWAY,
};
use crate::{Engine, Game, H2_LIMIT_NUM_BUILTINS, H2_LIMIT_RUNAWAY, Progs, QW_LIMIT_NUM_BUILTINS};

/// The size of id's signon buffer, 8192 (BUILTIN-13.3).
pub const BUILTIN_SIGNON_SIZE: usize = 8192;

/// QuakeWorld's `MAX_MSGLEN` and `MAX_DATAGRAM`, 1450 each: the size of every server message
/// buffer (QW-3.10).
pub const QW_MAX_MSGLEN: usize = 1450;

/// Hexen II's `NET_MAXMESSAGE`, the size of its datagram, reliable datagram and signon
/// buffer (H2-4.12).
pub const H2_NET_MAXMESSAGE: usize = 16_384;

/// Hexen II's `MAX_MODELS`, its model precache list (H2-4.8).
pub const H2_MAX_MODELS: usize = 512;

/// Hexen II's `MAX_SOUNDS` under its default protocol, 19, `MAX_SOUNDS_H2MP` (H2-4.8).
pub const H2_MAX_SOUNDS: usize = 512;

/// vkQuake's `MAX_DATAGRAM`, the size of its datagrams and multicast buffer (BUILTIN-18.40).
pub const VKQUAKE_MAX_DATAGRAM: usize = 64_000;

/// vkQuake's `SIGNON_SIZE`, the size of each of its signon buffers (BUILTIN-18.40).
pub const VKQUAKE_SIGNON_SIZE: usize = 31_500;

/// vkQuake's `MAX_MODELS` (BUILTIN-18.3).
pub const VKQUAKE_MAX_MODELS: usize = 8192;

/// vkQuake's `MAX_SOUNDS` (BUILTIN-18.3).
pub const VKQUAKE_MAX_SOUNDS: usize = 2048;
/// `MAX_PRECACHE_MODELS` in FTE's `engine/common/bothdefs.h` (FTEBI-2.2).
const FTE_MAX_MODELS: usize = 16384;
/// `MAX_PRECACHE_SOUNDS` in FTE's `engine/common/bothdefs.h` (FTEBI-2.2).
const FTE_MAX_SOUNDS: usize = 4096;

/// vkQuake's runaway count in LIMIT-4.3's terms: a run executes at most 0x1000000 statements
/// (BUILTIN-18.26).
pub const VKQUAKE_RUNAWAY: u32 = 0x0100_0001;

/// The count FTE's virtual machine starts a run's runaway counter from, `runaway = 100000000;`
/// in `PR_ExecuteCode` (FTEVM-15.7).
pub const FTE_RUNAWAY: u32 = 100_000_000;

/// The builtin numbers FTE's server has, 0 included: `builtin_t pr_builtin[1024];` (FTEBI-1.1).
pub const FTE_NUM_BUILTINS: u32 = 1024;

/// The most bytes that one print of FTE's writes: `char msg[MAXPRINTMSG]` has 4096, `Con_Printf`
/// gives `vsnprintf` one less, and the last of those is the ending 0 (FTEBI-2.6).
const FTE_LONGEST_PRINT: usize = 4096 - 2;
/// `cmd_text_buf`, the command buffer's size in id's engine (BUILTIN-11.5).
const COMMAND_BUFFER_SIZE: usize = 8192;
/// What the setting `cmd_maxbuffersize` starts at, which FTE's command buffer grows to.
const FTE_COMMAND_BUFFER_SIZE: usize = 65536;

/// A game with the engine that plays it (ENGT-3.16): the one value that says what a program is
/// run as.
///
/// [`Game`] alone decides what every engine of the game shares, such as the program's file and
/// its system definitions. What differs from engine to engine is a method here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GameProfile {
    game: Game,
    engine: Engine,
}

/// Which files of models an engine reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelFormats {
    /// The game's own: `.mdl` and the first version of `.spr` (MDL-1, SPR-1).
    Id,
    /// Also IQM, Half-Life's models and two more versions of `.spr` (FTEMDL-4, FTEMDL-15).
    Fte,
}

impl Default for GameProfile {
    /// Quake on id's engine.
    fn default() -> Self {
        Self::own(Game::Quake)
    }
}

impl GameProfile {
    /// Every pair of ENGT-3.16, each game's in [`Engine::ALL`] order.
    pub fn all() -> impl Iterator<Item = Self> {
        Game::ALL.into_iter().flat_map(Self::of_game)
    }

    /// The pairs of `game`, in [`Engine::ALL`] order.
    pub fn of_game(game: Game) -> impl Iterator<Item = Self> {
        Engine::ALL
            .into_iter()
            .filter_map(move |engine| Self::new(game, engine).ok())
    }

    /// `game` played by `engine` (ENGT-3.16).
    ///
    /// # Errors
    ///
    /// [`NotPlayed`] when `engine` does not play `game`.
    pub const fn new(game: Game, engine: Engine) -> Result<Self, NotPlayed> {
        match (game, engine) {
            (
                Game::Quake,
                Engine::Vanilla
                | Engine::QuakeSpasm
                | Engine::Ironwail
                | Engine::VkQuake
                | Engine::Fteqw
                | Engine::DarkPlaces
                | Engine::Kex,
            )
            | (Game::QuakeWorld, Engine::QuakeWorld | Engine::Fteqw)
            | (Game::Hexen2, Engine::Hexen2 | Engine::Fteqw) => Ok(Self { game, engine }),
            (Game::Quake, Engine::QuakeWorld | Engine::Hexen2)
            | (
                Game::QuakeWorld,
                Engine::Vanilla
                | Engine::QuakeSpasm
                | Engine::Ironwail
                | Engine::VkQuake
                | Engine::DarkPlaces
                | Engine::Kex
                | Engine::Hexen2,
            )
            | (
                Game::Hexen2,
                Engine::Vanilla
                | Engine::QuakeSpasm
                | Engine::Ironwail
                | Engine::VkQuake
                | Engine::DarkPlaces
                | Engine::Kex
                | Engine::QuakeWorld,
            ) => Err(NotPlayed { game, engine }),
        }
    }

    /// `game` on the engine made for it (ENGT-3.16): id's for Quake, `qwsv` for QuakeWorld and
    /// uHexen2 for Hexen II.
    #[must_use]
    pub const fn own(game: Game) -> Self {
        let engine = match game {
            Game::Quake => Engine::Vanilla,
            Game::QuakeWorld => Engine::QuakeWorld,
            Game::Hexen2 => Engine::Hexen2,
        };
        Self { game, engine }
    }

    /// The game that `progs`, the program of a game folder, is for, `game` when its header names
    /// none (ENGT-6.5), on the engine it was made for (ENGT-6.1): FTEQW for a program only it
    /// plays, the game's own engine for any other.
    #[must_use]
    pub fn of_program(game: Game, progs: &Progs<'_>) -> Self {
        let game = progs.game().unwrap_or(game);
        if progs.only_fte_plays() {
            Self {
                game,
                engine: Engine::Fteqw,
            }
        } else {
            Self::own(game)
        }
    }

    /// Whether the preview host has rules of the engine's own (ENGT-6.8). It plays any other
    /// engine's game as id's engine does.
    #[must_use]
    pub const fn has_own_play(self) -> bool {
        match self.engine {
            Engine::Vanilla
            | Engine::VkQuake
            | Engine::Fteqw
            | Engine::QuakeWorld
            | Engine::Hexen2 => true,
            Engine::QuakeSpasm | Engine::Ironwail | Engine::DarkPlaces | Engine::Kex => false,
        }
    }

    /// The first game `engine` plays, in [`Game::ALL`] order: Quake for FTEQW.
    #[must_use]
    pub const fn first_of(engine: Engine) -> Self {
        let game = match engine {
            Engine::Vanilla
            | Engine::QuakeSpasm
            | Engine::Ironwail
            | Engine::VkQuake
            | Engine::Fteqw
            | Engine::DarkPlaces
            | Engine::Kex => Game::Quake,
            Engine::QuakeWorld => Game::QuakeWorld,
            Engine::Hexen2 => Game::Hexen2,
        };
        Self { game, engine }
    }

    /// The game.
    #[must_use]
    pub const fn game(self) -> Game {
        self.game
    }

    /// The engine that plays it.
    #[must_use]
    pub const fn engine(self) -> Engine {
        self.engine
    }

    /// Whether programs run on FTE's virtual machine, with its opcodes and its memory
    /// (FTEVM-1.1); the game's own opcodes otherwise (VM-3.4, H2-3.1).
    #[must_use]
    pub const fn runs_fte_vm(self) -> bool {
        match self.engine {
            Engine::Fteqw => true,
            Engine::Vanilla
            | Engine::QuakeSpasm
            | Engine::Ironwail
            | Engine::VkQuake
            | Engine::DarkPlaces
            | Engine::Kex
            | Engine::QuakeWorld
            | Engine::Hexen2 => false,
        }
    }

    /// The most bytes that one print writes (FTEBI-2.6); `None` for an engine that writes them all.
    #[must_use]
    pub const fn longest_print(self) -> Option<usize> {
        match self.engine {
            Engine::Fteqw => Some(FTE_LONGEST_PRINT),
            Engine::Vanilla
            | Engine::QuakeSpasm
            | Engine::Ironwail
            | Engine::VkQuake
            | Engine::DarkPlaces
            | Engine::Kex
            | Engine::QuakeWorld
            | Engine::Hexen2 => None,
        }
    }

    /// The bytes that the commands waiting to run stay under (BUILTIN-11.5, FTEBI-14.5).
    #[must_use]
    pub const fn command_buffer_size(self) -> usize {
        match self.engine {
            Engine::Fteqw => FTE_COMMAND_BUFFER_SIZE,
            Engine::Vanilla
            | Engine::QuakeSpasm
            | Engine::Ironwail
            | Engine::VkQuake
            | Engine::DarkPlaces
            | Engine::Kex
            | Engine::QuakeWorld
            | Engine::Hexen2 => COMMAND_BUFFER_SIZE,
        }
    }

    /// Whether the host finds and starts the game as FTE does: its search path and program
    /// (FS-7 to FS-9), its first commands, and what its console does with them (FTEBI-53).
    #[must_use]
    pub const fn starts_as_fte(self) -> bool {
        match self.engine {
            Engine::Fteqw => true,
            Engine::Vanilla
            | Engine::QuakeSpasm
            | Engine::Ironwail
            | Engine::VkQuake
            | Engine::DarkPlaces
            | Engine::Kex
            | Engine::QuakeWorld
            | Engine::Hexen2 => false,
        }
    }

    /// Which files of models the engine reads.
    #[must_use]
    pub const fn model_formats(self) -> ModelFormats {
        match self.engine {
            Engine::Fteqw => ModelFormats::Fte,
            Engine::Vanilla
            | Engine::QuakeSpasm
            | Engine::Ironwail
            | Engine::VkQuake
            | Engine::DarkPlaces
            | Engine::Kex
            | Engine::QuakeWorld
            | Engine::Hexen2 => ModelFormats::Id,
        }
    }

    /// The entries in the engine's builtin table, which a builtin number must be below
    /// (VM-14.7): 79 for id's (LIMIT-5.1), 83 for QuakeWorld's (QW-3.1), 114 for Hexen II's
    /// (H2-2.3), 1024 for FTEQW's (FTEBI-1.1), and `None` for vkQuake, where every number
    /// reaches the dispatch (BUILTIN-18.1).
    #[must_use]
    pub const fn num_builtins(self) -> Option<u32> {
        match self.engine {
            Engine::VkQuake => None,
            Engine::Fteqw => Some(FTE_NUM_BUILTINS),
            Engine::Vanilla
            | Engine::QuakeSpasm
            | Engine::Ironwail
            | Engine::DarkPlaces
            | Engine::Kex
            | Engine::QuakeWorld
            | Engine::Hexen2 => Some(match self.game {
                Game::Quake => LIMIT_NUM_BUILTINS,
                Game::QuakeWorld => QW_LIMIT_NUM_BUILTINS,
                Game::Hexen2 => H2_LIMIT_NUM_BUILTINS,
            }),
        }
    }

    /// The count a run's runaway counter starts from, the run failing where it reaches 0
    /// (LIMIT-4.3): id's 100000 (LIMIT-4.1), one more for uHexen2 (H2-3.2), vkQuake's
    /// (BUILTIN-18.26), or FTEQW's, which counts only jumps, calls and returns (FTEVM-15.7).
    #[must_use]
    pub const fn runaway(self) -> u32 {
        match self.engine {
            Engine::Vanilla
            | Engine::QuakeSpasm
            | Engine::Ironwail
            | Engine::DarkPlaces
            | Engine::Kex
            | Engine::QuakeWorld => LIMIT_RUNAWAY,
            Engine::VkQuake => VKQUAKE_RUNAWAY,
            Engine::Fteqw => FTE_RUNAWAY,
            Engine::Hexen2 => H2_LIMIT_RUNAWAY,
        }
    }

    /// The bytes `WriteAngle` writes: id's one, vkQuake's two (`PRFL_SHORTANGLE`, BUILTIN-18.40).
    #[must_use]
    pub const fn angle_bytes(self) -> usize {
        match self.engine {
            Engine::VkQuake => core::mem::size_of::<i16>(),
            Engine::Vanilla
            | Engine::QuakeSpasm
            | Engine::Ironwail
            | Engine::Fteqw
            | Engine::DarkPlaces
            | Engine::Kex
            | Engine::QuakeWorld
            | Engine::Hexen2 => 1,
        }
    }

    /// The bytes `WriteCoord` writes: id's two, vkQuake's four (`PRFL_INT32COORD`, or
    /// `PRFL_FLOATCOORD` with the extensions, BUILTIN-18.40).
    #[must_use]
    pub const fn coord_bytes(self) -> usize {
        match self.engine {
            Engine::VkQuake => core::mem::size_of::<f32>(),
            Engine::Vanilla
            | Engine::QuakeSpasm
            | Engine::Ironwail
            | Engine::Fteqw
            | Engine::DarkPlaces
            | Engine::Kex
            | Engine::QuakeWorld
            | Engine::Hexen2 => core::mem::size_of::<i16>(),
        }
    }

    /// The bytes the datagram, the reliable datagram and the multicast buffer each hold: id's
    /// 1024 (BUILTIN-13.3), vkQuake's (BUILTIN-18.40), QuakeWorld's (QW-3.10) or Hexen II's
    /// (H2-4.12).
    #[must_use]
    pub const fn max_datagram(self) -> usize {
        match self.engine {
            Engine::VkQuake => VKQUAKE_MAX_DATAGRAM,
            Engine::Vanilla
            | Engine::QuakeSpasm
            | Engine::Ironwail
            | Engine::DarkPlaces
            | Engine::Kex
            | Engine::Fteqw
            | Engine::QuakeWorld
            | Engine::Hexen2 => match self.game {
                Game::Quake => LIMIT_MAX_DATAGRAM,
                Game::QuakeWorld => QW_MAX_MSGLEN,
                Game::Hexen2 => H2_NET_MAXMESSAGE,
            },
        }
    }

    /// The bytes one signon buffer holds, by the statements of [`Self::max_datagram`].
    #[must_use]
    pub const fn signon_size(self) -> usize {
        match self.engine {
            Engine::VkQuake => VKQUAKE_SIGNON_SIZE,
            Engine::Vanilla
            | Engine::QuakeSpasm
            | Engine::Ironwail
            | Engine::DarkPlaces
            | Engine::Kex
            | Engine::Fteqw
            | Engine::QuakeWorld
            | Engine::Hexen2 => match self.game {
                Game::Quake => BUILTIN_SIGNON_SIZE,
                Game::QuakeWorld => QW_MAX_MSGLEN,
                Game::Hexen2 => H2_NET_MAXMESSAGE,
            },
        }
    }

    /// The entries of the model precache list: 256 for Quake and QuakeWorld (LIMIT-6.2), 512
    /// for Hexen II (H2-4.8), 8192 for vkQuake (BUILTIN-18.3) and 16384 for FTEQW (FTEBI-2.2).
    #[must_use]
    pub const fn max_models(self) -> usize {
        match self.engine {
            Engine::VkQuake => VKQUAKE_MAX_MODELS,
            Engine::Fteqw => FTE_MAX_MODELS,
            Engine::Vanilla
            | Engine::QuakeSpasm
            | Engine::Ironwail
            | Engine::DarkPlaces
            | Engine::Kex
            | Engine::QuakeWorld
            | Engine::Hexen2 => match self.game {
                Game::Quake | Game::QuakeWorld => LIMIT_MAX_MODELS,
                Game::Hexen2 => H2_MAX_MODELS,
            },
        }
    }

    /// The entries of the sound precache list: 256 for Quake and QuakeWorld (LIMIT-6.2), 512
    /// for Hexen II (H2-4.8), 2048 for vkQuake (BUILTIN-18.3) and 4096 for FTEQW (FTEBI-2.2).
    #[must_use]
    pub const fn max_sounds(self) -> usize {
        match self.engine {
            Engine::VkQuake => VKQUAKE_MAX_SOUNDS,
            Engine::Fteqw => FTE_MAX_SOUNDS,
            Engine::Vanilla
            | Engine::QuakeSpasm
            | Engine::Ironwail
            | Engine::DarkPlaces
            | Engine::Kex
            | Engine::QuakeWorld
            | Engine::Hexen2 => match self.game {
                Game::Quake | Game::QuakeWorld => LIMIT_MAX_SOUNDS,
                Game::Hexen2 => H2_MAX_SOUNDS,
            },
        }
    }
}

/// A game and an engine that does not play it (ENGT-3.16).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotPlayed {
    /// The game.
    pub game: Game,
    /// The engine.
    pub engine: Engine,
}

impl core::fmt::Display for NotPlayed {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "the {} engine does not play {}",
            self.engine.name(),
            self.game.title()
        )
    }
}

impl core::error::Error for NotPlayed {}

#[cfg(test)]
mod tests;

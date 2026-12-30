// SPDX-License-Identifier: GPL-3.0-or-later

//! Which engine's rules the builtins follow: how many there are, and how much each list and message holds.

use qc_progs::{Game, OpcodeSet};

use super::message::{
    BUILTIN_SIGNON_SIZE, LIMIT_MAX_DATAGRAM, MessageDest, VKQUAKE_MAX_DATAGRAM, VKQUAKE_SIGNON_SIZE,
};
use super::precache::Precache;

/// `LIMIT_MAX_SOUNDS`, the sound precache list size (LIMIT-6.2), id's `MAX_SOUNDS`.
pub(super) const LIMIT_MAX_SOUNDS: usize = 256;

/// `LIMIT_MAX_MODELS`, the model precache list size (LIMIT-6.2), id's `MAX_MODELS`.
pub(super) const LIMIT_MAX_MODELS: usize = 256;

/// vkQuake's `MAX_SOUNDS` (BUILTIN-18.3).
pub(super) const VKQUAKE_MAX_SOUNDS: usize = 2048;

/// vkQuake's `MAX_MODELS` (BUILTIN-18.3).
pub(super) const VKQUAKE_MAX_MODELS: usize = 8192;

/// vkQuake's runaway count in LIMIT-4.3's terms: a run executes at most 0x1000000 statements
/// (BUILTIN-18.26).
pub(super) const VKQUAKE_RUNAWAY: u32 = 0x0100_0001;

/// FTEQW's `MAX_PRECACHE_SOUNDS` (FTEBI-2.2).
pub(super) const FTE_MAX_SOUNDS: usize = 4096;

/// FTEQW's `MAX_PRECACHE_MODELS` (FTEBI-2.2).
pub(super) const FTE_MAX_MODELS: usize = 16384;

/// FTEQW's runaway count in LIMIT-4.3's terms (FTEVM-14).
pub(super) const FTE_RUNAWAY: u32 = 100_000_000;

/// The numbers a server's builtins have, 0 included (FTEBI-1.1).
const FTE_NUMBERS: u32 = 1024;

/// FTEQW's `MAX_NQDATAGRAM`, the size of `sv.nqdatagram` (FTEBI-2.3).
const FTE_MAX_DATAGRAM: usize = 1024;

/// FTEQW's `MAX_NQMSGLEN` and `MAX_OVERALLMSGLEN`, the size of its other messages (FTEBI-2.3).
const FTE_MAX_MESSAGE: usize = 65536;

/// Whose rules the builtins follow where engines differ (BUILTIN-18).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EngineProfile {
    /// id's engine: its builtin table and its limits.
    #[default]
    Id,
    /// vkQuake's: every builtin number reaches the dispatch and its precache lists are longer
    /// (BUILTIN-18.1, BUILTIN-18.3).
    VkQuake,
    /// FTEQW's: its own table by name and number, and its limits (FTEBI-1, FTEBI-2).
    Fteqw,
}

impl EngineProfile {
    /// The engine that a program with these opcodes is played as: a program for FTEQW has FTEQW's
    /// builtins too, and any other has id's.
    #[must_use]
    pub const fn for_opcodes(opcodes: OpcodeSet) -> Self {
        match opcodes {
            OpcodeSet::Game => Self::Id,
            OpcodeSet::Fteqw => Self::Fteqw,
        }
    }

    /// The builtin numbers the engine's table has for a progs of `game`, as
    /// [`qc_vm::Builtins::limit`] gives them (VM-14.7): QuakeWorld's 83 (QW-3.1) and Hexen II's
    /// 114 (H2-2.3) unless the engine is FTEQW, whose 1024 any game has (FTEBI-1.1), and for Quake id's 79 (LIMIT-5.1) or none for vkQuake
    /// (BUILTIN-18.1).
    #[must_use]
    pub const fn builtin_limit(self, game: Game) -> Option<u32> {
        match (game, self) {
            (_, Self::Fteqw) => Some(FTE_NUMBERS),
            (Game::Quake, Self::Id)
            | (Game::QuakeWorld | Game::Hexen2, Self::Id | Self::VkQuake) => {
                Some(game.num_builtins())
            }
            (Game::Quake, Self::VkQuake) => None,
        }
    }

    /// The count each run's runaway counter starts from (LIMIT-4.3): id's
    /// [`qc_vm::LIMIT_RUNAWAY`], or vkQuake's [`VKQUAKE_RUNAWAY`] (BUILTIN-18.26).
    #[must_use]
    pub const fn runaway(self) -> u32 {
        match self {
            Self::Id => qc_vm::LIMIT_RUNAWAY,
            Self::VkQuake => VKQUAKE_RUNAWAY,
            Self::Fteqw => FTE_RUNAWAY,
        }
    }

    /// The bytes `WriteAngle` writes: id's one, vkQuake's two (`PRFL_SHORTANGLE`, BUILTIN-18.40)
    /// and FTEQW's two (FTEBI-2.3).
    #[must_use]
    pub const fn angle_bytes(self) -> usize {
        match self {
            Self::Id => 1,
            Self::VkQuake | Self::Fteqw => 2,
        }
    }

    /// The bytes `WriteCoord` writes: id's two, vkQuake's four (`PRFL_INT32COORD`, or
    /// `PRFL_FLOATCOORD` with the extensions, BUILTIN-18.40) and FTEQW's four (FTEBI-2.3).
    #[must_use]
    pub const fn coord_bytes(self) -> usize {
        match self {
            Self::Id => core::mem::size_of::<i16>(),
            Self::VkQuake | Self::Fteqw => core::mem::size_of::<f32>(),
        }
    }

    /// The size of message buffer `dest`, and `None` for a client's reliable message, which
    /// [`EngineState`] does not keep (BUILTIN-13.3, BUILTIN-18.40).
    #[must_use]
    pub const fn message_limit(self, dest: MessageDest) -> Option<usize> {
        match (self, dest) {
            (_, MessageDest::One) => None,
            (Self::Id, MessageDest::Broadcast | MessageDest::All | MessageDest::Multicast) => {
                Some(LIMIT_MAX_DATAGRAM)
            }
            (Self::Id, MessageDest::Init) => Some(BUILTIN_SIGNON_SIZE),
            (Self::VkQuake, MessageDest::Broadcast | MessageDest::All | MessageDest::Multicast) => {
                Some(VKQUAKE_MAX_DATAGRAM)
            }
            (Self::VkQuake, MessageDest::Init) => Some(VKQUAKE_SIGNON_SIZE),
            (Self::Fteqw, MessageDest::Broadcast) => Some(FTE_MAX_DATAGRAM),
            (Self::Fteqw, MessageDest::All | MessageDest::Init | MessageDest::Multicast) => {
                Some(FTE_MAX_MESSAGE)
            }
        }
    }

    /// The size of precache list `kind` (LIMIT-6.2, BUILTIN-18.3).
    #[must_use]
    pub const fn precache_limit(self, kind: Precache) -> usize {
        match (self, kind) {
            (Self::Id, Precache::Sound) => LIMIT_MAX_SOUNDS,
            (Self::Id, Precache::Model) => LIMIT_MAX_MODELS,
            (Self::VkQuake, Precache::Sound) => VKQUAKE_MAX_SOUNDS,
            (Self::VkQuake, Precache::Model) => VKQUAKE_MAX_MODELS,
            (Self::Fteqw, Precache::Sound) => FTE_MAX_SOUNDS,
            (Self::Fteqw, Precache::Model) => FTE_MAX_MODELS,
        }
    }
}

/// What a builtin number the profile's dispatch does not implement does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Unimplemented {
    /// The engine's error: `PF_Fixme` (BUILTIN-1.2, BUILTIN-18.2).
    #[default]
    Error,
    /// Nothing, returning 0: the compiler differential's choice, so a function a mod compiles
    /// for another engine runs to its end in both progs (DIFF-12.26).
    ReturnsZero,
}

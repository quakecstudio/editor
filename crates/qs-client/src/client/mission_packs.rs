// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-2001 Id Software, Inc.
// Copyright (C) 2002-2009 John Fitzgibbons and others
// Copyright (C) 2007-2008 Kristian Duske
// Copyright (C) 2010-2014 QuakeSpasm developers
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from andrei-drexler/ironwail@08d578136ff43d7d1ef38e636dfbfd3e844be7cd: Quake/common.c, COM_AddGameDirectory

//! The mission packs Quake is played with (CLIENT-3.4).

use qs_sim::GameKind;

/// The mission packs the client plays Quake with (CLIENT-3.2, CLIENT-3.4): neither, or either mission pack
/// or both, id's `standard_quake`, `hipnotic` and `rogue`. A mission pack's server sends the
/// active weapon as a bit number, and its status bar has its own branches (HUD-4, HUD-5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MissionPacks {
    /// `standard_quake`: neither mission pack.
    #[default]
    Standard,
    /// `hipnotic` alone.
    Hipnotic,
    /// `rogue` alone.
    Rogue,
    /// `hipnotic` and `rogue` both, as `-hipnotic -rogue` sets them: each pack's branches run.
    HipnoticRogue,
}

/// One of the two mission packs, which id's engine turns on with a flag of its own
/// (CLIENT-3.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MissionPack {
    /// Hipnotic's *Scourge of Armagon*, `-hipnotic`.
    Hipnotic,
    /// Rogue's *Dissolution of Eternity*, `-rogue`.
    Rogue,
}

/// The game directories that turn a mission pack's flag on, Ironwail's `COM_AddGameDirectory`
/// (CLIENT-3.4): "quakespasm enables mission pack flags automatically, so e.g. -game rogue
/// works without breaking the hud".
const MISSION_PACK_DIRS: [(&str, MissionPack); 3] = [
    ("rogue", MissionPack::Rogue),
    ("hipnotic", MissionPack::Hipnotic),
    ("quoth", MissionPack::Hipnotic),
];

impl MissionPacks {
    /// The game of a filesystem whose game directories after `id1` are `names` (FS-1.13): each
    /// named `hipnotic` or `quoth` turns Hipnotic's flag on and each named `rogue` Rogue's, in
    /// any letter case; any other name neither. `-hipnotic` and `-rogue` add their directories,
    /// so their flags come with them. Ironwail's `COM_AddGameDirectory`; implements CLIENT-3.4.
    #[must_use]
    pub fn for_game_dirs<S: AsRef<str>>(names: &[S]) -> Self {
        let mut game = Self::Standard;
        for name in names {
            let pack = MISSION_PACK_DIRS
                .iter()
                .find(|(dir, _)| name.as_ref().eq_ignore_ascii_case(dir));
            if let Some(&(_, pack)) = pack {
                game = game.with(pack);
            }
        }
        game
    }

    /// This game with `pack` turned on as well, as setting its flag does (CLIENT-3.4).
    #[must_use]
    pub const fn with(self, pack: MissionPack) -> Self {
        match (self, pack) {
            (Self::Standard | Self::Hipnotic, MissionPack::Hipnotic) => Self::Hipnotic,
            (Self::Standard | Self::Rogue, MissionPack::Rogue) => Self::Rogue,
            (Self::Rogue | Self::HipnoticRogue, MissionPack::Hipnotic)
            | (Self::Hipnotic | Self::HipnoticRogue, MissionPack::Rogue) => Self::HipnoticRogue,
        }
    }

    /// Whether `pack`'s flag is set (HUD-4, HUD-5).
    #[must_use]
    pub const fn has(self, pack: MissionPack) -> bool {
        match (self, pack) {
            (Self::Hipnotic | Self::HipnoticRogue, MissionPack::Hipnotic)
            | (Self::Rogue | Self::HipnoticRogue, MissionPack::Rogue) => true,
            (Self::Standard | Self::Rogue, MissionPack::Hipnotic)
            | (Self::Standard | Self::Hipnotic, MissionPack::Rogue) => false,
        }
    }

    /// How the server of this game sends the weapon (NET-4.4): as item bits in standard Quake,
    /// as a bit number with either pack, since both clear `standard_quake`.
    #[must_use]
    pub const fn server(self) -> GameKind {
        match self {
            Self::Standard => GameKind::Standard,
            Self::Hipnotic | Self::Rogue | Self::HipnoticRogue => GameKind::MissionPack,
        }
    }
}

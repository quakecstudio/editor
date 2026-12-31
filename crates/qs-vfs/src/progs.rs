// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, Q_InitProgs

//! The program file a server loads (ENGT-6.6).

use qc_progs::{Engine, Game, GameProfile};

use crate::{HostFs, Vfs};

/// Quake's program file, and the one a server loads when it finds no other.
const PROGS: &str = "progs.dat";
/// QuakeWorld's program file (QW-1.1).
const QW_PROGS: &str = "qwprogs.dat";

impl<H: HostFs> Vfs<H> {
    /// The program file that the server of `profile` loads for the map `map` (ENGT-6.6).
    #[must_use]
    pub fn server_progs(&self, profile: GameProfile, map: &str) -> String {
        match (profile.game(), profile.engine()) {
            (Game::Hexen2, _) => self.hexen2_progs(map),
            (Game::Quake | Game::QuakeWorld, Engine::Fteqw) => self.nearer_progs().to_owned(),
            (
                game @ (Game::Quake | Game::QuakeWorld),
                Engine::Vanilla
                | Engine::QuakeSpasm
                | Engine::Ironwail
                | Engine::VkQuake
                | Engine::DarkPlaces
                | Engine::Kex
                | Engine::QuakeWorld
                | Engine::Hexen2,
            ) => game
                .progs_files()
                .iter()
                .copied()
                .find(|name| self.find(name.as_bytes()).is_some())
                .unwrap_or(PROGS)
                .to_owned(),
        }
    }

    /// `Q_InitProgs`' choice of the nearer file, `FS_FLocateFile`'s depth of each compared.
    fn nearer_progs(&self) -> &'static str {
        let ids = self.path_ids();
        // A game directory nearer the head has the larger id.
        let nearness = |name: &str| {
            self.find(name.as_bytes())
                .and_then(|file| ids.get(file.element()).copied())
        };
        if nearness(QW_PROGS) > nearness(PROGS) {
            QW_PROGS
        } else {
            PROGS
        }
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, Q_InitProgs

//! The search path of each engine and game, and the program file its server loads.

use core::cmp::Ordering;

use qc_progs::{Game, GameProfile};

use crate::{BaseFolders, HostFs, Vfs, VfsError};

/// Quake's program file, and the one a server loads when it finds no other.
const PROGS: &str = "progs.dat";
/// QuakeWorld's program file (QW-1.1).
const QW_PROGS: &str = "qwprogs.dat";
/// What a name for a program gets when it has no extension.
const PROGS_EXTENSION: &str = ".dat";
/// FTE passes over a name for a program that is this long.
const LONGEST_NAME: usize = 64;

impl<H: HostFs> Vfs<H> {
    /// The search path that the engine and the game of `profile` build from the command line `args`,
    /// with `gamedir` the game directory of QuakeWorld's server (QW-15.1): FTE's (FS-7), Quake's
    /// (FS-1), QuakeWorld's or Hexen II's (H2-8).
    ///
    /// # Errors
    ///
    /// Those of [`Vfs::new`], [`Vfs::quake_world`] and [`Vfs::hexen2`]. FTE's search path has none.
    pub fn for_profile<S: AsRef<str>>(
        host: H,
        profile: GameProfile,
        args: &[S],
        default_basedir: &str,
        gamedir: Option<&str>,
    ) -> Result<Self, VfsError> {
        if profile.starts_as_fte() {
            return Ok(Self::fteqw(host, args, default_basedir));
        }
        match profile.game() {
            Game::Quake => Self::new(host, args, default_basedir),
            Game::QuakeWorld => Self::quake_world(host, args, default_basedir, gamedir),
            Game::Hexen2 => Self::hexen2(host, args, default_basedir),
        }
    }

    /// The program file that the server of `profile` loads for the map `map` (ENGT-6.9). `named` is
    /// FTE's setting `sv_progs`, which no other engine reads.
    #[must_use]
    pub fn server_progs(&self, profile: GameProfile, map: &str, named: Option<&str>) -> String {
        if profile.starts_as_fte() {
            return self.fteqw_progs(profile.game(), map, named);
        }
        match profile.game() {
            Game::Hexen2 => self.hexen2_progs(map),
            Game::Quake | Game::QuakeWorld => self.own_progs(profile.game()).to_owned(),
        }
    }

    /// The first of `game`'s own files that the search path has (QW-1.1).
    fn own_progs(&self, game: Game) -> &'static str {
        game.progs_files()
            .iter()
            .copied()
            .find(|name| self.find(name.as_bytes()).is_some())
            .unwrap_or(PROGS)
    }

    /// `Q_InitProgs`: the file that a server of FTE's loads.
    ///
    /// Implements FTEBI-53.6.
    fn fteqw_progs(&self, game: Game, map: &str, named: Option<&str>) -> String {
        let named = named
            .filter(|name| !name.is_empty() && name.len() < LONGEST_NAME && !name.starts_with('*'));
        let chosen = named.map_or_else(
            || self.listed_progs(map, self.nearer_progs(game)),
            |name| {
                // `COM_DefaultExtension`.
                let file = name.rsplit('/').next().unwrap_or_default();
                let extension = if file.contains('.') {
                    ""
                } else {
                    PROGS_EXTENSION
                };
                format!("{name}{extension}")
            },
        );
        [chosen.as_str(), QW_PROGS, PROGS]
            .into_iter()
            .find(|name| self.find(name.as_bytes()).is_some())
            .unwrap_or(PROGS)
            .to_owned()
    }

    /// The nearer of the two files, and `game`'s own of two as near.
    fn nearer_progs(&self, game: Game) -> &'static str {
        // A file that is missing is the farthest.
        let depth = |name: &str| {
            let depth = self.depth(name.as_bytes(), BaseFolders::Level);
            depth.unwrap_or(usize::MAX)
        };
        match depth(PROGS).cmp(&depth(QW_PROGS)) {
            Ordering::Less => PROGS,
            Ordering::Greater => QW_PROGS,
            Ordering::Equal => self.own_progs(game),
        }
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/common.c, COM_InitFilesystem, COM_Gamedir, COM_CheckRegistered

//! QuakeWorld's search path (QW-15.1, QW-15.2): `id1` and `qw` under the base directory, then
//! the folders the mod is built on (QW-15.13), then the game directory `COM_Gamedir` sets,
//! which the server's `gamedir` command chooses.

use std::path::PathBuf;

use crate::{FS_GAMENAME, HostFs, MissionPack, Vfs, VfsError, com_check_parm, value};

/// The directory QuakeWorld's `COM_InitFilesystem` adds after `id1`.
pub const QW_GAMENAME: &str = "qw";

/// What `COM_Gamedir` refuses in a directory's name: "Gamedir should be a single filename, not
/// a path".
const PATH_PARTS: [&str; 4] = ["..", "/", "\\", ":"];

/// Whether `dir` is a single file name, as `COM_Gamedir` and `SV_Gamedir_f` check it: no `..`,
/// `/`, `\` or `:` in it (QW-15.2).
#[must_use]
pub fn is_single_filename(dir: &str) -> bool {
    !PATH_PARTS.iter().any(|part| dir.contains(part))
}

impl<H: HostFs> Vfs<H> {
    /// QuakeWorld's search path for the command-line `args`, with `gamedir` the game directory
    /// the server's `gamedir` command last set, when one did: id's QuakeWorld
    /// `COM_InitFilesystem`, then `COM_Gamedir (gamedir)`, then `COM_CheckRegistered` as the
    /// server (`SERVERONLY`) runs it. `default_basedir` is the base directory with no
    /// `-basedir`.
    ///
    /// Every `-game` but the last names a folder the mod is built on, searched after the mod and
    /// before `qw` whatever `gamedir` is; the last is the host's to set with `gamedir`.
    ///
    /// Implements QW-15.1, QW-15.2 and QW-15.13.
    ///
    /// # Errors
    ///
    /// [`VfsError::Archive`] when an archive opens but does not load (FS-1.6) and
    /// [`VfsError::CorruptedDataFile`] (FS-4.2).
    pub fn quake_world<S: AsRef<str>>(
        host: H,
        args: &[S],
        default_basedir: &str,
        gamedir: Option<&str>,
    ) -> Result<Self, VfsError> {
        let args: Vec<&str> = args.iter().map(AsRef::as_ref).collect();
        // `if (i && i < com_argc-1) strcpy (com_basedir, com_argv[i+1]);`
        let basedir = com_check_parm(&args, "-basedir")
            .and_then(|index| value(&args, index))
            .unwrap_or(default_basedir)
            .to_owned();
        let mut vfs = Self {
            host,
            elements: Vec::new(),
            game_dir: String::new(),
            game_names: Vec::new(),
            basedir: PathBuf::from(&basedir),
            modified: false,
            proghack: false,
            registered: true,
            rules: crate::Rules::Quake,
            edition: None,
            mission_pack: MissionPack::Absent,
        };
        vfs.com_add_game_directory(&basedir, FS_GAMENAME)?;
        vfs.com_add_game_directory(&basedir, QW_GAMENAME)?;
        let games: Vec<&str> = args
            .iter()
            .enumerate()
            .filter(|&(_, &arg)| arg == "-game")
            .filter_map(|(index, _)| value(&args, index))
            .collect();
        if let Some((_, bases)) = games.split_last() {
            for base in bases {
                vfs.com_gamedir(&basedir, base)?;
            }
        }
        if let Some(dir) = gamedir {
            vfs.com_gamedir(&basedir, dir)?;
        }
        // QW-15.1: the server's `COM_CheckRegistered` has no "You must have the registered
        // version to play QuakeWorld", which only the client builds.
        vfs.modified = false;
        vfs.com_check_registered()?;
        Ok(vfs)
    }

    /// `COM_Gamedir (dir)` on the base search path (QW-15.2): a name that is not a single
    /// file name, or the one already in use, changes nothing; `id1` and `qw` leave the base
    /// path alone; any other adds `<basedir>/<dir>` and its archives.
    fn com_gamedir(&mut self, basedir: &str, dir: &str) -> Result<(), VfsError> {
        // `if (!strcmp(gamedirfile, dir)) return;`, `gamedirfile` being the last directory
        // added, `qw`; then `if (!strcmp(dir,"id1") || !strcmp(dir, "qw")) return;`.
        if !is_single_filename(dir) || dir == QW_GAMENAME || dir == FS_GAMENAME {
            return Ok(());
        }
        self.com_add_game_directory(basedir, dir)
    }
}

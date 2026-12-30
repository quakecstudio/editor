// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PF_Common_RegisterCvars
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/fs.c, FS_ChangeGame

//! The settings FTEQW's builtins read, with what FTE starts them at (FTEBI-2.1).

use qc_progs::Game;

/// How FTE reads a character of a game's text: `com_parseutf8` in the settings it runs for the
/// game it finds, `QCFG` and `HEX2CFG`.
pub(super) const fn text_encoding(game: Game) -> &'static str {
    match game {
        Game::Quake | Game::QuakeWorld => "0",
        Game::Hexen2 => "-1",
    }
}

/// Each setting's name and its value until something sets it.
pub(super) const SETTINGS: &[(&str, &str)] = &[
    ("developer", "0"),
    ("dpcompat_console", "0"),
    ("dpcompat_findradiusarealinks", "0"),
    ("dpcompat_strcat_limit", ""),
    ("pr_autocreatecvars", "1"),
    ("pr_brokenfloatconvert", "0"),
    ("pr_droptofloorunits", "256"),
    ("pr_enable_uriget", "1"),
    ("pr_sourcedir", "src"),
    ("pr_tempstringsize", "4096"),
    ("sv_gameplayfix_blowupfallenzombies", "0"),
    ("sv_gameplayfix_droptofloorstartsolid", "0"),
    ("sv_gameplayfix_findradiusdistancetobox", "0"),
    ("sv_gameplayfix_nolinknonsolid", "1"),
    ("sv_highchars", "1"),
    ("utf8_enable", "0"),
];

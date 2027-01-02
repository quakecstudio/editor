// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/cvar.c, Cvar_FindVar, Cvar_Get2

//! The names that FTE's settings go by (FTEBI-2.8, FTEBI-8.1).

/// The characters that no setting's name may have.
pub(crate) const REFUSED: &[u8] = b"\"^$ \t\r\n;";

/// `"%f"` without the zeros at its end, as a setting is given a number.
#[must_use]
pub fn written(value: f32) -> String {
    let text = format!("{value:.6}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// The second names of settings, `name2`, each with the name of the setting it stands for.
pub const SECOND_NAMES: [(&str, &str); 24] = [
    // Not FTE's: the name that uHexen2, and so our host, has for the class of the player.
    ("cl_playerclass", "_cl_playerclass"),
    ("com_gamename", "com_protocolname"),
    ("edgefriction", "pm_edgefriction"),
    ("fs_basedir", "fs_basepath"),
    ("fs_gamedir", "fs_gamepath"),
    ("fs_gamename", "com_fullgamename"),
    ("fs_homedir", "fs_homepath"),
    ("game", "fs_game"),
    ("max_edicts", "pr_maxedicts"),
    // In FTE `musicvolume` is the first name and `bgmvolume`, id's own, the second.
    ("musicvolume", "bgmvolume"),
    ("progs", "sv_progs"),
    ("prvm_language", "lang"),
    ("s_volume", "volume"),
    ("snd_doppler", "s_doppler"),
    ("snd_doppler_max", "s_doppler_max"),
    ("snd_doppler_min", "s_doppler_min"),
    ("snd_localvolume", "s_localvolume"),
    ("snd_soundradius", "s_nominaldistance"),
    (
        "sv_gameplayfix_multiplethinksperframe",
        "sv_gameplayfix_multiplethinks",
    ),
    ("sv_jumpstep", "pm_airstep"),
    ("sv_maxpitch", "maxpitch"),
    ("sv_minpitch", "minpitch"),
    ("sv_nomsec", "sv_nqplayerphysics"),
    ("sv_stepheight", "pm_stepheight"),
];

/// The second name of the setting `name`.
pub(crate) fn second_name(name: &str) -> Option<&'static str> {
    let mut names = SECOND_NAMES.iter();
    let found = names.find(|(_, first)| first.eq_ignore_ascii_case(name))?;
    Some(found.0)
}

/// The name of the setting that has `name` as its second one.
pub(crate) fn first_name(name: &str) -> Option<&'static str> {
    let mut names = SECOND_NAMES.iter();
    let found = names.find(|(second, _)| second.eq_ignore_ascii_case(name))?;
    Some(found.1)
}

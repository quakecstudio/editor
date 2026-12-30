// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PF_Common_RegisterCvars
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/fs.c, FS_ChangeGame

//! The settings FTEQW's builtins read, with what FTE starts them at (FTEBI-2.1).

use qc_progs::Game;

/// A list of settings, each with the text it starts with.
type Settings = &'static [(&'static str, &'static str)];

/// The settings of the server that FTE sets for the game it finds, `QCFG` and `HEX2CFG`.
pub(super) const fn of_game(game: Game) -> Settings {
    match game {
        Game::Quake | Game::QuakeWorld => &[("com_parseutf8", "0"), ("sv_bigcoords", "")],
        Game::Hexen2 => &[
            ("com_parseutf8", "-1"),
            ("sv_maxspeed", "640"),
            ("sv_mintic", "0.05"),
            ("sv_sound_land", "fx/thngland.wav"),
            ("sv_sound_watersplash", "misc/hith2o.wav"),
            ("sv_walkpitch", "0"),
        ],
    }
}

/// Each setting's name and its value until something sets it.
pub(super) const SETTINGS: Settings = &[
    ("_pext_infoblobs", "0"),
    ("_pext_vrinputs", "0"),
    ("addon0", ""),
    ("addon1", ""),
    ("addon2", ""),
    ("addon3", ""),
    ("addon4", ""),
    ("addon5", ""),
    ("addon6", ""),
    ("addon7", ""),
    ("addon8", ""),
    ("addon9", ""),
    ("addon10", ""),
    ("addon11", ""),
    ("addon12", ""),
    ("addon13", ""),
    ("addon14", ""),
    ("addon15", ""),
    ("cl_rollangle", "2.0"),
    ("cl_rollspeed", "200"),
    ("developer", "0"),
    ("dpcompat_console", "0"),
    ("dpcompat_findradiusarealinks", "0"),
    ("cl_warncmd", "1"),
    ("com_parseutf8", "1"),
    ("cmd_gamecodelevel", "29"),
    ("dpcompat_noretouchground", "0"),
    ("dpcompat_precachesoundhack", "0"),
    ("dpcompat_strcat_limit", ""),
    ("fraglog_details", "1"),
    ("loc_name_ga", "ga"),
    ("loc_name_gl", "gl"),
    ("loc_name_lg", "lg"),
    ("loc_name_mh", "mh"),
    ("loc_name_ng", "ng"),
    ("loc_name_pent", "pent"),
    ("loc_name_quad", "quad"),
    ("loc_name_ra", "ra"),
    ("loc_name_ring", "ring"),
    ("loc_name_rl", "rl"),
    ("loc_name_separator", "-"),
    ("loc_name_sng", "sng"),
    ("loc_name_ssg", "ssg"),
    ("loc_name_suit", "suit"),
    ("loc_name_ya", "ya"),
    ("lang", ""),
    ("maxpitch", ""),
    ("minpitch", ""),
    ("pm_airstep", ""),
    ("pm_autobunny", ""),
    ("pm_bunnyfriction", ""),
    ("pm_bunnyspeedcap", ""),
    ("pm_edgefriction", ""),
    ("pm_flyfriction", ""),
    ("pm_ktjump", ""),
    ("pm_pground", ""),
    ("pm_slidefix", ""),
    ("pm_slidyslopes", ""),
    ("pm_stepdown", ""),
    ("pm_stepheight", ""),
    ("pm_walljump", ""),
    ("pm_watersinkspeed", ""),
    ("pr_allowbutton1", "1"),
    ("pr_autocreatecvars", "1"),
    ("pr_brokenfloatconvert", "0"),
    ("pr_droptofloorunits", "256"),
    ("pr_compatabilitytest", "0"),
    ("pr_enable_uriget", "1"),
    // FTE hides it, because maps ask for it that have no use for it.
    ("pr_ext_dp_qc_getsurface", ""),
    ("pr_imitatemvdsv", "0"),
    ("pr_no_parsecommand", "0"),
    ("pr_overridebuiltins", "1"),
    ("pr_sourcedir", "src"),
    ("pr_ssqc_progs", ""),
    ("pr_tempstringsize", "4096"),
    ("sv_accelerate", "10"),
    ("sv_aim", "2"),
    ("sv_airaccelerate", "0.7"),
    ("sv_bigcoords", "1"),
    ("sv_brokenmovetypes", "0"),
    ("sv_cheats", "0"),
    ("sv_csqcdebug", "0"),
    ("sv_friction", "4"),
    ("sv_gameplayfix_blowupfallenzombies", "0"),
    ("sv_gameplayfix_droptofloorstartsolid", "0"),
    ("sv_gameplayfix_findradiusdistancetobox", "0"),
    ("sv_gameplayfix_grenadebouncedownslopes", "0"),
    ("sv_gameplayfix_honest_tracelines", "1"),
    ("sv_gameplayfix_multiplethinks", "1"),
    ("sv_gameplayfix_noairborncorpse", "0"),
    ("sv_gameplayfix_nolinknonsolid", "1"),
    ("sv_gameplayfix_setmodelrealbox", "0"),
    ("sv_gameplayfix_setmodelsize_qw", "0"),
    ("sv_gameplayfix_spawnbeforethinks", "0"),
    ("sv_gameplayfix_stepdown", "0"),
    ("sv_gameplayfix_trappedwithin", "0"),
    ("sv_gravity", "800"),
    ("sv_highchars", "1"),
    ("sv_limittics", "3"),
    ("sv_listen_dp", "0"),
    ("sv_loadentfiles", "1"),
    ("sv_loadentfiles_dir", ""),
    ("sv_maxaim", "22"),
    ("sv_maxspeed", "320"),
    ("sv_maxtic", "0.1"),
    ("sv_maxvelocity", "10000"),
    ("sv_mintic", "0"),
    ("sv_nopvs", "0"),
    ("sv_nqplayerphysics", "auto"),
    ("sv_pushplayers", "0"),
    ("sv_readonlyworld", "1"),
    ("sv_sound_land", "demon/dland2.wav"),
    ("sv_sound_watersplash", "misc/h2ohit1.wav"),
    ("sv_spectatormaxspeed", "500"),
    ("sv_stopspeed", "100"),
    ("sv_wallfriction", "1"),
    ("sv_wateraccelerate", "10"),
    ("sv_waterfriction", "4"),
    ("tp_loadlocs", "1"),
    ("tp_name_someplace", "someplace"),
    ("utf8_enable", "0"),
];

/// The characters no setting's name may have.
pub(crate) const REFUSED: &[u8] = b"\"^$ \t\r\n;";

/// The other names of settings, `name2`, each with the setting it stands for.
pub(crate) const OTHER_NAMES: [(&str, &str); 8] = [
    ("prvm_language", "lang"),
    ("edgefriction", "pm_edgefriction"),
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

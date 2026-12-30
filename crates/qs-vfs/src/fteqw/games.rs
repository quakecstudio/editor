// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/fs.c, FS_DirHasGame

//! The games FTE knows (FS-7.3): what tells each one, the folders it is in, and the settings it
//! starts with.

/// One game: a row of FTE's `gamemode_info`.
#[derive(Debug)]
pub(crate) struct Game {
    /// Its name in a manifest. With a `-` before it, the option that chooses it.
    pub(crate) name: &'static str,
    /// Its name for a person.
    pub(crate) title: &'static str,
    /// The names that servers and clients of it look for each other by.
    pub(crate) protocol: &'static str,
    /// The files of the base directory that tell it. One is enough.
    pub(crate) telling: &'static [&'static str],
    /// Its folders, the one searched last first, as a manifest writes them.
    pub(crate) folders: &'static [&'static str],
    /// The file its settings are saved in.
    pub(crate) config: &'static str,
    /// The console commands it starts with.
    pub(crate) commands: &'static [&'static [&'static str]],
}

/// What every game of Quake's gets.
const QUAKE_COMMON: &[&str] = &[
    "set sv_listen_nq 2",
    "set v_gammainverted 1",
    "set cl_download_mapsrc \"https://maps.quakeworld.nu/all/\"",
    "set con_stayhidden 0",
    "set allow_download_pakcontents 2",
    "set allow_download_refpackages 0",
    "set r_meshpitch -1",
    "r_sprite_backfacing 1",
    "set sv_bigcoords \"\"",
    "map_autoopenportals 1",
    "sv_port 27500 26000",
    "set r_polygonoffset_submodel_offset 25",
    "set r_polygonoffset_submodel_factor 0.05",
    "set ruleset_allow_fbmodels 1",
    "set sv_demoExtensions \"\"",
    "set mod_h2holey_bugged 1",
];

/// What Quake gets after [`QUAKE_COMMON`].
const QUAKE: &[&str] = &[
    "set com_parseutf8 0",
    "set cl_cursor_scale 0.2",
    "set cl_cursor_bias_x 7.5",
    "set cl_cursor_bias_y 0.8",
];

/// What the 2021 rerelease gets after [`QUAKE_COMMON`].
const RERELEASE: &[&str] = &[
    "set com_parseutf8 1",
    "set campaign 0",
    "set net_enable_dtls 1",
    "set sv_mintic 0.016666667",
    "set sv_maxtic $sv_mintic",
    "set cl_netfps 60",
];

/// What a game that looks like NetQuake's engine gets after Quake's.
const NETQUAKE: &[&str] = &[
    "cfg_save_auto 1",
    "fps_preset nq",
    "set cl_loopbackprotocol auto",
    "cl_sbar 1",
    "set plug_sbar 0",
    "set sv_port 26000",
    "cl_defaultport 26000",
    "set m_preset_chosen 1",
    "set vid_wait 1",
    "set cl_demoreel 1",
];

/// QuakeSpasm's look.
const SPASM: &[&str] = &[
    "fps_preset builtin_spasm",
    "set cl_demoreel 0",
    "cl_sbar 2",
    "set gl_load24bit 1",
];

/// FitzQuake's look.
const FITZ: &[&str] = &[
    "fps_preset builtin_spasm",
    "cl_sbar 2",
    "set gl_load24bit 1",
];

/// Tenebrae's look.
const TENEBRAE: &[&str] = &["fps_preset builtin_tenebrae"];

/// ezQuake's look.
const EZQUAKE: &[&str] = &["fps_preset fast"];

/// The settings of the mod Nehahra.
const NEHAHRA: &[&str] = &[
    "set nospr32 0",
    "set cutscene 1",
    "alias startmap_sp \"map nehstart\"",
    "r_fb_bmodels 0",
    "r_fb_models 0",
];

/// Hexen II.
const HEXEN2: &[&str] = &[
    "set v_gammainverted 1",
    "set com_parseutf8 -1",
    "set gl_font gfx/hexen2",
    "set in_builtinkeymap 0",
    "set_calc cl_playerclass int (random * 5) + 1",
    "set cl_forwardspeed 200",
    "set cl_backspeed 200",
    "cl_sidespeed 225",
    "set sv_maxspeed 640",
    "cl_run 0",
    "set watervis 1",
    "set r_lavaalpha 1",
    "set r_lavastyle -2",
    "set r_wateralpha 0.5",
    "set sv_pupglow 1",
    "gl_shaftlight 0.5",
    "sv_mintic 0.05",
    "set r_meshpitch -1",
    "set r_meshroll -1",
    "r_sprite_backfacing 1",
    "set mod_warnmodels 0",
    "set cl_model_bobbing 1",
    "sv_sound_watersplash \"misc/hith2o.wav\"",
    "sv_sound_land \"fx/thngland.wav\"",
    "set sv_walkpitch 0",
];

/// Half-Life.
const HALF_LIFE: &[&str] = &["plug_load ffmpeg"];

/// Half-Life 2.
const HALF_LIFE_2: &[&str] = &["plug_load ode;plug_load hl2"];

/// Every game whose programs are QuakeC, in the order FTE looks for them.
pub(crate) const GAMES: &[Game] = &[
    Game {
        name: "quake_rerel",
        title: "Quake Re-Release",
        protocol: "FTE-QuakeRerelease",
        telling: &["QuakeEX.kpf"],
        folders: &["id1", "*fte"],
        config: "fte.cfg",
        commands: &[QUAKE_COMMON, RERELEASE],
    },
    Game {
        name: "quake",
        title: "Quake",
        protocol: "FTE-Quake DarkPlaces-Quake",
        telling: &["id1/pak0.pak", "id1/quake.rc"],
        folders: &["id1", "qw", "*fte"],
        config: "fte.cfg",
        commands: &[QUAKE_COMMON, QUAKE],
    },
    Game {
        name: "afterquake",
        title: "AfterQuake",
        protocol: "FTE-Quake",
        telling: &["id1/pak0.pak", "id1/quake.rc"],
        folders: &["id1", "qw", "*fte"],
        config: "fte.cfg",
        commands: &[QUAKE_COMMON, QUAKE],
    },
    Game {
        name: "netquake",
        title: "NetQuake",
        protocol: "FTE-Quake DarkPlaces-Quake",
        telling: &["id1/pak0.pak", "id1/quake.rc"],
        folders: &["id1"],
        config: "ftenq.cfg",
        commands: &[QUAKE_COMMON, QUAKE, NETQUAKE],
    },
    Game {
        name: "spasm",
        title: "FauxSpasm",
        protocol: "FTE-Quake DarkPlaces-Quake",
        telling: &["quakespasm.pak"],
        folders: &["/id1"],
        config: "ftenq.cfg",
        commands: &[QUAKE_COMMON, QUAKE, NETQUAKE, SPASM],
    },
    Game {
        name: "fitz",
        title: "FauxFitz",
        protocol: "FTE-Quake DarkPlaces-Quake",
        telling: &["id1/pak0.pak", "id1/quake.rc"],
        folders: &["id1"],
        config: "ftenq.cfg",
        commands: &[QUAKE_COMMON, QUAKE, NETQUAKE, FITZ],
    },
    Game {
        name: "tenebrae",
        title: "FauxTenebrae",
        protocol: "FTE-Quake DarkPlaces-Quake",
        telling: &["tenebrae/Pak0.pak", "id1/quake.rc"],
        folders: &["id1", "tenebrae"],
        config: "ftenq.cfg",
        commands: &[QUAKE_COMMON, QUAKE, NETQUAKE, TENEBRAE],
    },
    Game {
        name: "ezquake",
        title: "ezFTE",
        protocol: "FTE-Quake",
        telling: &["id1/pak0.pak", "id1/quake.rc"],
        folders: &["id1", "qw", "*ezquake"],
        config: "config.cfg",
        commands: &[QUAKE_COMMON, QUAKE, EZQUAKE],
    },
    Game {
        name: "hipnotic",
        title: "Quake: Scourge of Armagon",
        protocol: "FTE-Hipnotic",
        telling: &["hipnotic/pak0.pak", "hipnotic/gfx.wad"],
        folders: &["id1", "qw", "hipnotic", "*fte"],
        config: "fte.cfg",
        commands: &[QUAKE_COMMON, QUAKE],
    },
    Game {
        name: "rogue",
        title: "Quake: Dissolution of Eternity",
        protocol: "FTE-Rogue",
        telling: &["rogue/pak0.pak", "rogue/gfx.wad"],
        folders: &["id1", "qw", "rogue", "*fte"],
        config: "fte.cfg",
        commands: &[QUAKE_COMMON, QUAKE],
    },
    Game {
        name: "dopa",
        title: "Quake: Dimensions of the Past",
        protocol: "FTE-Quake DarkPlaces-Quake",
        telling: &["dopa/pak0.pak"],
        folders: &["id1", "qw", "dopa", "*fte"],
        config: "fte.cfg",
        commands: &[QUAKE_COMMON, RERELEASE],
    },
    Game {
        name: "mg1",
        title: "Quake: Dimension of the Machine",
        protocol: "FTE-Quake DarkPlaces-Quake",
        telling: &["mga/pak0.pak"],
        folders: &["id1", "qw", "mg1", "*fte"],
        config: "fte.cfg",
        commands: &[QUAKE_COMMON, RERELEASE],
    },
    Game {
        name: "quoth",
        title: "Quake: Quoth",
        protocol: "FTE-Quake",
        telling: &["quoth/pak0.pak"],
        folders: &["id1", "qw", "quoth", "*fte"],
        config: "fte.cfg",
        commands: &[QUAKE_COMMON, QUAKE],
    },
    Game {
        name: "nehahra",
        title: "Quake: Seal Of Nehahra",
        protocol: "FTE-Quake",
        telling: &["nehahra/pak0.pak"],
        folders: &["id1", "qw", "nehahra", "*fte"],
        config: "fte.cfg",
        commands: &[QUAKE_COMMON, QUAKE, NEHAHRA],
    },
    Game {
        name: "librequake",
        title: "LibreQuake",
        protocol: "LibreQuake",
        telling: &["lq1/pak0.pak", "lq1/gfx.pk3", "lq1/quake.rc"],
        folders: &["lq1"],
        config: "fte.cfg",
        commands: &[QUAKE_COMMON, QUAKE],
    },
    Game {
        name: "portals",
        title: "Hexen II MP",
        protocol: "FTE-H2MP",
        telling: &["portals/hexen.rc", "portals/pak3.pak"],
        folders: &["data1", "portals", "*fteh2"],
        config: "fte.cfg",
        commands: &[HEXEN2],
    },
    Game {
        name: "hexen2",
        title: "Hexen II",
        protocol: "FTE-Hexen2",
        telling: &["data1/pak0.pak"],
        folders: &["data1", "*fteh2"],
        config: "fte.cfg",
        commands: &[HEXEN2],
    },
    Game {
        name: "halflife",
        title: "Rad-Therapy",
        protocol: "Rad-Therapy",
        telling: &["valve/liblist.gam"],
        folders: &["valve"],
        config: "fte.cfg",
        commands: &[HALF_LIFE],
    },
    Game {
        name: "gunman",
        title: "Gunman Chronicles",
        protocol: "Rad-Therapy",
        telling: &["rewolf/liblist.gam"],
        folders: &["rewolf"],
        config: "fte.cfg",
        commands: &[HALF_LIFE],
    },
    Game {
        name: "halflife2",
        title: "Rad-Therapy II",
        protocol: "Rad-Therapy-II",
        telling: &["hl2/gameinfo.txt"],
        folders: &["hl2", "hl2mp"],
        config: "fte.cfg",
        commands: &[HALF_LIFE_2],
    },
    Game {
        name: "gmod9",
        title: "Free Will",
        protocol: "Rad-Therapy-II",
        telling: &["gmod9/gameinfo.txt"],
        folders: &["css", "hl2", "hl2mp", "gmod9"],
        config: "fte.cfg",
        commands: &[HALF_LIFE_2],
    },
];

impl Game {
    /// The game a manifest calls `name`.
    pub(crate) fn named(name: &str) -> Option<&'static Self> {
        GAMES.iter().find(|game| game.name == name)
    }

    /// The console commands it starts with, a line each.
    pub(crate) fn text(&self) -> String {
        let mut text = String::new();
        for line in self.commands.iter().copied().flatten() {
            text.push_str(line);
            text.push('\n');
        }
        text
    }
}

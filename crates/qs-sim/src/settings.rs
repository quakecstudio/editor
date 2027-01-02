// SPDX-License-Identifier: GPL-3.0-or-later

//! The settings id's server and host register (PHYS-12), such as `sv_gravity`. They are made with
//! id's defaults when a game starts. The program reads and sets them with `cvar` and `cvar_set`,
//! the engine's own code reads them by [`Setting`], and a host by [`World::setting`].

use qc_builtins::engine_state::Cvars;
use qc_builtins::math::q_atof;
use qc_progs::{Game, GameProfile, Progs};

use crate::clients::ClientId;
use crate::world::{World, WorldError};

/// FTE's `pm_edgefriction` while it is empty.
const EDGE_FRICTION: f32 = 2.0;

/// QuakeSpasm's setting for the edicts the next map has room for (NET-6.12).
pub(crate) const MAX_EDICTS: &str = "max_edicts";

/// Every setting `SV_Init` and `Host_InitLocal` register that the server reads, and the
/// default each is declared with (`WinQuake/sv_main.c`, `sv_phys.c`, `sv_user.c`,
/// `pr_cmds.c`, `pr_edict.c`, `host.c`, `net_main.c`, `cl_main.c`); `skill`, `deathmatch`, `coop`
/// and `teamplay` the engine already has.
pub(crate) const SERVER_SETTINGS: [(&str, &str); 36] = [
    // NET-6.12: QuakeSpasm's "`{"max_edicts", "8192", CVAR_NONE}`" (`Quake/host.c`).
    (MAX_EDICTS, "8192"),
    ("hostname", "UNNAMED"),
    ("_cl_name", "player"),
    ("_cl_color", "0"),
    ("sv_maxvelocity", "2000"),
    ("sv_gravity", "800"),
    ("sv_friction", "4"),
    ("edgefriction", "2"),
    ("sv_stopspeed", "100"),
    ("sv_maxspeed", "320"),
    ("sv_accelerate", "10"),
    ("sv_idealpitchscale", "0.8"),
    ("sv_aim", "0.93"),
    ("sv_nostep", "0"),
    ("host_framerate", "0"),
    ("host_speeds", "0"),
    ("sys_ticrate", "0.05"),
    ("serverprofile", "0"),
    ("fraglimit", "0"),
    ("timelimit", "0"),
    ("samelevel", "0"),
    ("noexit", "0"),
    ("developer", "0"),
    ("pausable", "1"),
    ("temp1", "0"),
    // PHYS-12.4, `PR_Init`'s.
    ("nomonsters", "0"),
    ("gamecfg", "0"),
    ("scratch1", "0"),
    ("scratch2", "0"),
    ("scratch3", "0"),
    ("scratch4", "0"),
    ("savedgamecfg", "0"),
    ("saved1", "0"),
    ("saved2", "0"),
    ("saved3", "0"),
    ("saved4", "0"),
];

/// Every setting uHexen2's server and host register that the server reads, with the default
/// each is declared with (H2-13.7): `hexen2/sv_main.c`'s `SV_Init`, `sv_user.c`, `sv_phys.c`,
/// `host.c`'s `Host_InitLocal`, `net_main.c`, `cl_main.c` and `h2shared/pr_cmds.c` and
/// `pr_edict.c`; `skill`, `deathmatch`, `coop`, `teamplay`, `randomclass`, `sv_ce_scale` and
/// `sv_ce_max_size` the engine already has (H2-2.5).
pub(crate) const HEXEN2_SERVER_SETTINGS: [(&str, &str); 47] = [
    ("hostname", "UNNAMED"),
    ("_cl_name", "player"),
    ("_cl_color", "0"),
    ("_cl_playerclass", "1"),
    ("sv_maxvelocity", "2000"),
    ("sv_gravity", "800"),
    ("sv_friction", "4"),
    ("edgefriction", "2"),
    ("sv_stopspeed", "100"),
    ("sv_maxspeed", "640"),
    ("sv_accelerate", "10"),
    ("sv_altnoclip", "1"),
    ("sv_idealpitchscale", "0.8"),
    ("sv_idealrollscale", "0.8"),
    ("sv_aim", "0.93"),
    ("sv_nostep", "0"),
    ("sv_walkpitch", "0"),
    ("sv_flypitch", "20"),
    ("sv_sound_distance", "800"),
    ("sv_update_player", "1"),
    ("sv_update_monsters", "1"),
    ("sv_update_missiles", "1"),
    ("sv_update_misc", "1"),
    ("host_framerate", "0"),
    ("host_speeds", "0"),
    ("sys_ticrate", "0.05"),
    ("serverprofile", "0"),
    ("fraglimit", "0"),
    ("timelimit", "0"),
    ("samelevel", "0"),
    ("noexit", "0"),
    ("developer", "0"),
    ("pausable", "1"),
    ("temp1", "0"),
    ("sys_adaptive", "1"),
    ("max_temp_edicts", "30"),
    // PHYS-12.4, `PR_Init`'s.
    ("nomonsters", "0"),
    ("gamecfg", "0"),
    ("scratch1", "0"),
    ("scratch2", "0"),
    ("scratch3", "0"),
    ("scratch4", "0"),
    ("savedgamecfg", "0"),
    ("saved1", "0"),
    ("saved2", "0"),
    ("saved3", "0"),
    ("saved4", "0"),
];

/// Every setting QuakeWorld's server registers (QW-7.6), with the default each is declared
/// with (`QW/server/sv_main.c`, `sv_phys.c`, `sv_user.c`, `pr_cmds.c`; `QW/client/net_chan.c`),
/// but `qport`, which `Netchan_Init` sets to a random number, and the system file's own; and
/// `registered`, which the world creates for either game (FS-4.5).
pub(crate) const QUAKEWORLD_SERVER_SETTINGS: [(&str, &str); 44] = [
    ("allow_download", "1"),
    ("allow_download_maps", "1"),
    ("allow_download_models", "1"),
    ("allow_download_skins", "1"),
    ("allow_download_sounds", "1"),
    ("cl_rollangle", "2.0"),
    ("cl_rollspeed", "200"),
    ("deathmatch", "1"),
    ("developer", "0"),
    ("filterban", "1"),
    ("fraglimit", "0"),
    ("hostname", "unnamed"),
    ("maxclients", "8"),
    ("maxspectators", "8"),
    ("password", ""),
    ("pausable", "1"),
    ("rcon_password", ""),
    ("samelevel", "0"),
    ("showdrop", "0"),
    ("showpackets", "0"),
    ("spawn", "0"),
    ("spectator_password", ""),
    ("sv_accelerate", "10"),
    ("sv_aim", "2"),
    ("sv_airaccelerate", "0.7"),
    ("sv_friction", "4"),
    ("sv_gravity", "800"),
    ("sv_highchars", "1"),
    ("sv_mapcheck", "1"),
    ("sv_maxspeed", "320"),
    ("sv_maxtic", "0.1"),
    ("sv_maxvelocity", "2000"),
    ("sv_mintic", "0.03"),
    ("sv_phs", "1"),
    ("sv_spectalk", "1"),
    ("sv_spectatormaxspeed", "500"),
    ("sv_stopspeed", "100"),
    ("sv_wateraccelerate", "10"),
    ("sv_waterfriction", "4"),
    ("teamplay", "0"),
    ("timelimit", "0"),
    ("timeout", "65"),
    ("watervis", "0"),
    ("zombietime", "2"),
];

/// The settings of [`QUAKEWORLD_SERVER_SETTINGS`] QuakeWorld's server declares serverinfo,
/// `cvar_t`'s fourth field `true`, in the order `SV_InitLocal` registers them, each copied into
/// `svs.info` as it is set (QW-9.4).
pub(crate) const QUAKEWORLD_SERVERINFO: [&str; 10] = [
    "fraglimit",
    "timelimit",
    "teamplay",
    "samelevel",
    "maxclients",
    "maxspectators",
    "hostname",
    "deathmatch",
    "spawn",
    "watervis",
];

/// QuakeWorld's `VERSION`, 2.40 (`QW/client/bothdefs.h`), as `SV_InitLocal` writes it to the
/// serverinfo's `*version`, `va("%4.2f", VERSION)` (QW-9.4).
pub(crate) const QUAKEWORLD_VERSION: &str = "2.40";

/// The client's settings the preview host reads, with id's defaults (CON-7.1):
/// `WinQuake/cl_input.c` (the speeds), `cl_main.c` (the mouse and look settings),
/// `gl_screen.c` (`viewsize`, `fov`), `view.c` (the view's, VIEW-6.2, but those of
/// [`QUAKE_VIEW_SETTINGS`]) and `snd_dma.c` (the volumes), each also QuakeWorld's
/// (`QW/client/`) with the same default. One table, as id's one executable has one, so the
/// console and the progs' `cvar` reach them.
pub(crate) const CLIENT_SETTINGS: [(&str, &str); 77] = [
    ("cl_upspeed", "200"),
    ("cl_forwardspeed", "200"),
    ("cl_backspeed", "200"),
    ("cl_sidespeed", "350"),
    ("cl_movespeedkey", "2.0"),
    ("cl_yawspeed", "140"),
    ("cl_pitchspeed", "150"),
    ("cl_anglespeedkey", "1.5"),
    ("lookspring", "0"),
    ("lookstrafe", "0"),
    ("sensitivity", "3"),
    ("m_pitch", "0.022"),
    ("m_yaw", "0.022"),
    ("m_forward", "1"),
    ("m_side", "0.8"),
    ("viewsize", "100"),
    ("fov", "90"),
    ("gamma", "1"),
    ("lcd_x", "0"),
    ("cl_rollspeed", "200"),
    ("cl_rollangle", "2.0"),
    ("cl_bob", "0.02"),
    ("cl_bobcycle", "0.6"),
    ("cl_bobup", "0.5"),
    ("v_kicktime", "0.5"),
    ("v_kickroll", "0.6"),
    ("v_kickpitch", "0.6"),
    ("v_iyaw_cycle", "2"),
    ("v_iroll_cycle", "0.5"),
    ("v_ipitch_cycle", "1"),
    ("v_iyaw_level", "0.3"),
    ("v_iroll_level", "0.1"),
    ("v_ipitch_level", "0.3"),
    ("v_idlescale", "0"),
    ("crosshair", "0"),
    ("cl_crossx", "0"),
    ("cl_crossy", "0"),
    ("gl_cshiftpercent", "100"),
    ("v_centermove", "0.15"),
    ("v_centerspeed", "500"),
    ("bgmvolume", "1"),
    ("volume", "0.7"),
    // VIEW-7.1: `gl_screen.c`'s `scr_conspeed`, `scr_centertime`, `showram`, `showturtle`,
    // `showpause` and `scr_printspeed`, and `console.c`'s `con_notifytime`.
    ("scr_conspeed", "300"),
    ("scr_centertime", "2"),
    ("showram", "1"),
    ("showturtle", "0"),
    ("showpause", "1"),
    ("scr_printspeed", "8"),
    ("con_notifytime", "3"),
    // CON-7.6: Ironwail's `r_lerplightstyles` and `gl_zfix`, "`1`" (`Quake/gl_rmain.c`), and
    // QuakeSpasm's `r_litwater`, "`1`".
    ("r_lerplightstyles", "1"),
    ("gl_zfix", "1"),
    ("r_litwater", "1"),
    // RRE-5.1: QuakeSpasm's `scr_usekfont`, "`0`" (`Quake/gl_screen.c`), which the
    // rerelease's `quake.rc` sets.
    ("scr_usekfont", "0"),
    // REND-13.10: QuakeSpasm's screen settings (`Quake/gl_screen.c`, `Quake/gl_draw.c`), which
    // its look reads; `cl_gun_fovscale` is registered and read nowhere at its commit.
    ("scr_menuscale", "1"),
    ("scr_sbarscale", "1"),
    ("scr_sbaralpha", "0.75"),
    ("scr_conwidth", "0"),
    ("scr_conscale", "1"),
    ("scr_crosshairscale", "1"),
    ("scr_showfps", "0"),
    ("scr_clock", "0"),
    ("scr_conalpha", "0.5"),
    ("fov_adapt", "1"),
    ("cl_gun_fovscale", "1"),
    ("devstats", "0"),
    // CLIENT-11.2: QuakeSpasm's `host_maxfps` and `host_timescale` (`Quake/host.c`).
    ("host_maxfps", "72"),
    ("host_timescale", "0"),
    // REND-13.14: QuakeSpasm's `contrast` (`Quake/gl_vidsdl.c`).
    ("contrast", "1"),
    // REND-13.15 to REND-13.17: QuakeSpasm's `gl_fullbrights`, `gl_overbright` and
    // `gl_overbright_models` (`Quake/gl_rmain.c`), `gl_texturemode` and `gl_texture_anisotropy`
    // (`Quake/gl_texmgr.c`).
    ("gl_fullbrights", "1"),
    ("gl_overbright", "1"),
    ("gl_overbright_models", "1"),
    ("gl_texturemode", "GL_LINEAR_MIPMAP_LINEAR"),
    ("gl_texture_anisotropy", "1"),
    // REND-4.14: `WinQuake/gl_rmain.c`'s and `QW/client/gl_rmain.c`'s "`{"gl_nocolors","0"}`".
    ("gl_nocolors", "0"),
    // BSP-19.1: QuakeSpasm's `external_ents` (`Quake/gl_model.c`).
    ("external_ents", "1"),
    // WAD3-4.1: QuakeSpasm's `external_textures` (`Quake/gl_model.c`).
    ("external_textures", "1"),
    // BSP-26.1: QuakeSpasm's `external_vis` (`Quake/gl_model.c`).
    ("external_vis", "1"),
];

/// `WinQuake/view.c`'s settings QuakeWorld's has not (VIEW-6.2): `lcd_yaw` and the eye's
/// offsets, with id's defaults.
pub(crate) const QUAKE_VIEW_SETTINGS: [(&str, &str); 4] = [
    ("lcd_yaw", "0"),
    ("scr_ofsx", "0"),
    ("scr_ofsy", "0"),
    ("scr_ofsz", "0"),
];

/// uHexen2's GL client's settings Quake's has not, or has with another default, with their
/// defaults: `gl_rmain.c`'s dynamic lights (H2-20.3, H2-20.4), and those named below.
pub(crate) const HEXEN2_CLIENT_SETTINGS: [(&str, &str); 18] = [
    // H2-25.15: `gl_screen.c`'s `{"viewsize", "110", CVAR_ARCHIVE}`, over Quake's 100.
    ("viewsize", "110"),
    ("gl_colored_dynamic_lights", "0"),
    ("gl_extra_dynamic_lights", "0"),
    // H2-22.4: `gl_rmain.c`'s `{"r_wateralpha", "0.33", CVAR_ARCHIVE}`.
    ("r_wateralpha", "0.33"),
    // H2-22.9: `gl_rmain.c`'s `{"gl_playermip", "0", CVAR_NONE}`.
    ("gl_playermip", "0"),
    // H2-22.11: `gl_rmain.c`'s `{"gl_glows", "0", CVAR_ARCHIVE}`, `{"gl_other_glows", "0",
    // CVAR_ARCHIVE}` and `{"gl_missile_glows", "1", CVAR_ARCHIVE}`.
    ("gl_glows", "0"),
    ("gl_other_glows", "0"),
    ("gl_missile_glows", "1"),
    // H2-23.8: `sbar.c`'s `{"dm_mode", "1", CVAR_ARCHIVE}`, `{"sbtrans", "0", CVAR_ARCHIVE}`,
    // `{"dmtrans", "0", CVAR_ARCHIVE}` and `{"barspeed", "5", CVAR_NONE}`, as `Sbar_Init`
    // registers them.
    ("dm_mode", "1"),
    ("sbtrans", "0"),
    ("dmtrans", "0"),
    ("barspeed", "5"),
    // H2-25.4: `view.c`'s `{"v_centerrollspeed", "125", CVAR_NONE}`.
    ("v_centerrollspeed", "125"),
    // H2-25.14: `view.c`'s `{"crosshaircolor", "75", CVAR_ARCHIVE}; // 79 seemed too bright`.
    ("crosshaircolor", "75"),
    // H2-26.10: `snd_dma.c`'s `{"bgmtype", "cd", CVAR_ARCHIVE};	// cd or midi`.
    ("bgmtype", "cd"),
    // H2-27.14: the options' own: `bgmusic.c`'s `{"bgm_extmusic", "1", CVAR_ARCHIVE}`,
    // `vid_sdl.c`'s `{"_enable_mouse", "1", CVAR_ARCHIVE}` and `chase.c`'s
    // `{"chase_active", "0", CVAR_NONE}`.
    ("bgm_extmusic", "1"),
    ("_enable_mouse", "1"),
    ("chase_active", "0"),
];

/// The settings QuakeWorld's client registers that its frame reads (QW-14.9 to QW-14.15,
/// VIEW-5.5, VIEW-6.3), with the default each is declared with: `QW/client/cl_pred.c`
/// (`cl_nopred`, `pushlatency`), `cl_main.c` (`cl_maxfps`, `cl_predict_players`,
/// `cl_predict_players2`, `cl_solid_players`, `show_fps`), `cl_input.c` (`cl_nodelta`) and
/// `view.c` (`crosshaircolor`, `v_contentblend`).
pub(crate) const QUAKEWORLD_CLIENT_SETTINGS: [(&str, &str); 23] = [
    ("cl_nopred", "0"),
    // QW-21.10 to QW-21.12, QW-21.14: `QW/client/cl_main.c`'s "`{"cl_timeout", "60"}`",
    // "`{"rcon_address", ""}`" and "`{"localid", ""}`"; `rcon_password` is the server's too.
    ("cl_timeout", "60"),
    ("rcon_address", ""),
    ("localid", ""),
    // QW-15.11: `QW/client/cmd.c`'s "`{"cl_warncmd", "0"}`".
    ("cl_warncmd", "0"),
    ("pushlatency", "-999"),
    ("cl_maxfps", "0"),
    ("cl_predict_players", "1"),
    ("cl_predict_players2", "1"),
    ("cl_solid_players", "1"),
    ("cl_nodelta", "0"),
    ("crosshaircolor", "79"),
    ("v_contentblend", "1"),
    ("show_fps", "0"),
    // QW-16.1, QW-16.3: `QW/client/cl_main.c`'s "`{"cl_sbar", "0", true}`" and
    // "`{"cl_hudswap", "0", true}`".
    ("cl_sbar", "0"),
    ("cl_hudswap", "0"),
    // QW-17.1: `QW/client/gl_rmain.c`'s "`{"r_netgraph","0"}`".
    ("r_netgraph", "0"),
    // QW-18.1: `QW/client/gl_screen.c`'s "`{"scr_allowsnap", "1"}`", which nothing reads.
    ("scr_allowsnap", "1"),
    // QW-19.1: `QW/client/cl_cam.c`'s "`{"cl_hightrack", "0" }`" and "`{"cl_chasecam", "0"}`".
    ("cl_hightrack", "0"),
    ("cl_chasecam", "0"),
    // QW-25.2, QW-25.3: `QW/client/skin.c`'s "`{"baseskin", "base"}`" and "`{"noskins",
    // "0"}`".
    ("baseskin", "base"),
    ("noskins", "0"),
    // QW-25.6: `QW/client/gl_rmain.c`'s "`{"gl_playermip","0"}`".
    ("gl_playermip", "0"),
];

/// The settings above that id declares archived (`cvar_t`'s third field `true`), which
/// `Cvar_WriteVariables` writes to the configuration (INPUT-4.1): `WinQuake/cl_main.c`,
/// `cl_input.c`, `view.c`, `gl_screen.c` and `snd_dma.c`.
pub(crate) const ARCHIVED: [&str; 43] = [
    "_cl_name",
    "_cl_color",
    "lookspring",
    "lookstrafe",
    "sensitivity",
    "m_pitch",
    "m_yaw",
    "m_forward",
    "m_side",
    "cl_forwardspeed",
    "cl_backspeed",
    "gamma",
    "crosshair",
    "viewsize",
    "bgmvolume",
    "volume",
    // PHYS-12.4: `pr_edict.c`'s five declared "`true`".
    "savedgamecfg",
    "saved1",
    "saved2",
    "saved3",
    "saved4",
    // CON-7.6: the two Ironwail declares `CVAR_ARCHIVE`.
    "r_lerplightstyles",
    "gl_zfix",
    // QuakeWorld's `cl_maxfps`, `{"cl_maxfps", "0", true}` (`QW/client/cl_main.c`).
    "cl_maxfps",
    // REND-13.10: QuakeSpasm's screen settings it declares `CVAR_ARCHIVE`.
    "scr_menuscale",
    "scr_sbarscale",
    "scr_sbaralpha",
    "scr_conwidth",
    "scr_conscale",
    "scr_crosshairscale",
    "scr_conalpha",
    "fov_adapt",
    "cl_gun_fovscale",
    // CLIENT-11.2: "`{"host_maxfps", "72", CVAR_ARCHIVE}`".
    "host_maxfps",
    // REND-13.14: "`{"contrast", "1", CVAR_ARCHIVE}`".
    "contrast",
    // REND-13.15 to REND-13.17: each "`CVAR_ARCHIVE`".
    "gl_fullbrights",
    "gl_overbright",
    "gl_overbright_models",
    "gl_texturemode",
    "gl_texture_anisotropy",
    // BSP-19.1: "`{"external_ents", "1", CVAR_ARCHIVE}`".
    "external_ents",
    // WAD3-4.1: "`{"external_textures", "1", CVAR_ARCHIVE}`".
    "external_textures",
    // BSP-26.1: "`{"external_vis", "1", CVAR_ARCHIVE}`".
    "external_vis",
];

/// The settings QuakeWorld's client archives besides [`ARCHIVED`]: `QW/client/view.c`'s
/// `{"crosshaircolor", "79", true}`, `{"cl_crossx", "0", true}` and `{"cl_crossy", "0",
/// true}`, which Quake's does not archive, and `QW/client/cl_main.c`'s `cl_sbar` and
/// `cl_hudswap`.
pub(crate) const QUAKEWORLD_ARCHIVED: [&str; 5] = [
    "crosshaircolor",
    "cl_crossx",
    "cl_crossy",
    "cl_sbar",
    "cl_hudswap",
];

/// The settings Hexen II's GL client archives besides [`ARCHIVED`], `engine/hexen2/gl_rmain.c`'s
/// "`{"gl_colored_dynamic_lights", "0", CVAR_ARCHIVE}`" and
/// "`{"gl_extra_dynamic_lights", "0", CVAR_ARCHIVE}`" (H2-20.4), and `engine/hexen2/view.c`'s
/// `cl_crossx`, `cl_crossy` and `crosshaircolor`, each `CVAR_ARCHIVE` (H2-25.14).
pub(crate) const HEXEN2_ARCHIVED: [&str; 15] = [
    "gl_colored_dynamic_lights",
    "gl_extra_dynamic_lights",
    "r_wateralpha",
    "gl_glows",
    "gl_other_glows",
    "gl_missile_glows",
    "dm_mode",
    "sbtrans",
    "dmtrans",
    "cl_crossx",
    "cl_crossy",
    "crosshaircolor",
    "bgmtype",
    "bgm_extmusic",
    "_enable_mouse",
];

/// A setting the server's own code reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Setting {
    /// `sv_maxvelocity`, `SV_CheckVelocity`'s bound (PHYS-6.3).
    MaxVelocity,
    /// `sv_gravity` (PHYS-6.4).
    Gravity,
    /// `sv_friction` (PHYS-9.3, PHYS-9.5).
    Friction,
    /// `edgefriction`, the friction's factor at an edge (PHYS-9.3).
    EdgeFriction,
    /// `sv_stopspeed` (PHYS-9.3).
    StopSpeed,
    /// `sv_maxspeed` (PHYS-9.2, PHYS-9.5).
    MaxSpeed,
    /// `sv_accelerate` (PHYS-9.4, PHYS-9.5).
    Accelerate,
    /// `sv_idealpitchscale` (NET-4.2).
    IdealPitchScale,
    /// `sv_aim`, `aim`'s cone (WORLD-8.8).
    Aim,
    /// `sv_nostep`, which stops stepping up stairs (PHYS-8.3).
    NoStep,
    /// `teamplay`, which `aim` reads (WORLD-8.8).
    Teamplay,
    /// `pausable`, which lets a client pause (PHYS-11.8).
    Pausable,
    /// QuakeWorld's `sv_mintic`, the least time between physics runs (QW-5.2).
    MinTic,
    /// QuakeWorld's `sv_maxtic`, the most time one physics run moves (QW-5.2).
    MaxTic,
    /// QuakeWorld's `sv_spectatormaxspeed` (QW-10.12).
    SpectatorMaxSpeed,
    /// QuakeWorld's `sv_airaccelerate`, which `movevars` holds and no move reads (QW-10.1).
    AirAccelerate,
    /// QuakeWorld's `sv_wateraccelerate` (QW-10.9).
    WaterAccelerate,
    /// QuakeWorld's `sv_waterfriction` (QW-10.10).
    WaterFriction,
    /// QuakeWorld's server's `cl_rollangle`, the most a move leans the player (QW-11.2).
    RollAngle,
    /// QuakeWorld's server's `cl_rollspeed`, the side speed of the most lean (QW-11.2).
    RollSpeed,
    /// QuakeWorld's `sv_mapcheck`, which drops a client whose map checksum differs (QW-13.8).
    MapCheck,
    /// Hexen II's `sv_altnoclip`, which moves a noclipping player as Quake II does (H2-17.1).
    AltNoclip,
}

impl Setting {
    /// The setting's name.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::MaxVelocity => "sv_maxvelocity",
            Self::Gravity => "sv_gravity",
            Self::Friction => "sv_friction",
            Self::EdgeFriction => "edgefriction",
            Self::StopSpeed => "sv_stopspeed",
            Self::MaxSpeed => "sv_maxspeed",
            Self::Accelerate => "sv_accelerate",
            Self::IdealPitchScale => "sv_idealpitchscale",
            Self::Aim => "sv_aim",
            Self::NoStep => "sv_nostep",
            Self::Teamplay => "teamplay",
            Self::Pausable => "pausable",
            Self::MinTic => "sv_mintic",
            Self::MaxTic => "sv_maxtic",
            Self::SpectatorMaxSpeed => "sv_spectatormaxspeed",
            Self::AirAccelerate => "sv_airaccelerate",
            Self::WaterAccelerate => "sv_wateraccelerate",
            Self::WaterFriction => "sv_waterfriction",
            Self::RollAngle => "cl_rollangle",
            Self::RollSpeed => "cl_rollspeed",
            Self::MapCheck => "sv_mapcheck",
            Self::AltNoclip => "sv_altnoclip",
        }
    }

    /// What FTE takes the setting to be while its text is empty (FTEBI-2.7), with its server's
    /// other settings `cvars`.
    pub(crate) fn when_empty(self, cvars: &Cvars) -> f32 {
        match self {
            Self::EdgeFriction => EDGE_FRICTION,
            // One player may pause, and those of a deathmatch may not.
            Self::Pausable if cvars.value("deathmatch").is_none_or(|on| on == 0.0) => 1.0,
            _ => 0.0,
        }
    }
}

/// The settings `game`'s server registers (PHYS-12.1, QW-7.6, H2-13.7).
pub(crate) const fn server_settings(game: Game) -> &'static [(&'static str, &'static str)] {
    match game {
        Game::Quake => &SERVER_SETTINGS,
        Game::QuakeWorld => &QUAKEWORLD_SERVER_SETTINGS,
        Game::Hexen2 => &HEXEN2_SERVER_SETTINGS,
    }
}

/// A list of settings, each with its default.
type Settings = &'static [(&'static str, &'static str)];

/// The settings that FTE's host has whatever the game, each with FTE's first value (FTEBI-2.1,
/// FTEBI-2.7). Its console, its choice of a program (FTEBI-53.2, FTEBI-53.6) and its builtins
/// read some of them, and a program can ask for any.
const FTE_SETTINGS: [(&str, &str); 149] = [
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
    ("cl_expsprite", "1"),
    ("cl_lerp_maxdistance", "200"),
    ("cl_lerp_maxinterval", "0.3"),
    ("cl_model_bobbing", "0"),
    ("cl_part_density_fade", "1024"),
    ("cl_part_density_fade_start", "1024"),
    ("cl_rollangle", "2.0"),
    ("cl_rollspeed", "200"),
    ("cl_staticsounds", "1"),
    ("cl_warncmd", "1"),
    ("cmd_gamecodelevel", "29"),
    ("com_parseutf8", "1"),
    ("developer", "0"),
    ("dpcompat_console", "0"),
    ("dpcompat_findradiusarealinks", "0"),
    ("dpcompat_noretouchground", "0"),
    ("dpcompat_precachesoundhack", "0"),
    ("dpcompat_stats", "0"),
    ("dpcompat_strcat_limit", ""),
    ("ezcompat_markup", "1"),
    ("fraglimit", ""),
    ("fraglog_details", "1"),
    ("hostname", "unnamed"),
    // FTE starts it with the computer's language.
    ("lang", ""),
    ("mastervolume", "1"),
    ("maxpitch", ""),
    ("minpitch", ""),
    ("pausable", ""),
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
    ("pr_compatabilitytest", "0"),
    ("pr_droptofloorunits", "256"),
    ("pr_enable_uriget", "1"),
    // FTE hides it, because maps ask for it that have no use for it.
    ("pr_ext_dp_qc_getsurface", ""),
    ("pr_imitatemvdsv", "0"),
    ("pr_maxedicts", "131072"),
    ("pr_no_parsecommand", "0"),
    ("pr_nonetaccess", "0"),
    ("pr_overridebuiltins", "1"),
    ("pr_sourcedir", "src"),
    ("pr_tempstringsize", "4096"),
    ("r_bluelight_colour", "0.5 0.5 3.0 200"),
    ("r_brightlight_colour", "2.0 1.0 0.5 400"),
    ("r_dimlight_colour", "2.0 1.0 0.5 200"),
    ("r_explosionlight", "1"),
    ("r_explosionlight_colour", "4.0 2.0 0.5"),
    ("r_explosionlight_fade", "0.784 0.92 0.48"),
    ("r_greenlight_colour", "0.5 3.0 0.5 200"),
    ("r_lightflicker", "1"),
    ("r_meshpitch", "-1"),
    ("r_meshroll", "1"),
    ("r_powerupglow", "1"),
    ("r_redlight_colour", "3.0 0.5 0.5 200"),
    ("r_rocketlight", "1"),
    ("r_rocketlight_colour", "2.0 1.0 0.25 200"),
    ("s_doppler", "0"),
    ("s_doppler_max", "2"),
    ("s_doppler_min", "0.5"),
    ("s_localvolume", "1"),
    ("s_nominaldistance", "1000"),
    ("samelevel", ""),
    ("snd_playbackrate", "1"),
    ("spawn", ""),
    ("sv_accelerate", "10"),
    ("sv_aim", "2"),
    ("sv_airaccelerate", "0.7"),
    ("sv_bigcoords", "1"),
    ("sv_brokenmovetypes", "0"),
    ("sv_cheats", "0"),
    ("sv_csqcdebug", "0"),
    ("sv_cullentities_trace", ""),
    ("sv_cullplayers_trace", ""),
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
    ("sv_gamespeed", "1"),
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
    ("sv_progs", ""),
    ("sv_pushplayers", "0"),
    ("sv_readonlyworld", "1"),
    ("sv_reliable_sound", "0"),
    ("sv_sound_land", "demon/dland2.wav"),
    ("sv_sound_watersplash", "misc/h2ohit1.wav"),
    ("sv_specprint", "3"),
    ("sv_spectatormaxspeed", "500"),
    ("sv_stopspeed", "100"),
    ("sv_wallfriction", "1"),
    ("sv_wateraccelerate", "10"),
    ("sv_waterfriction", "4"),
    ("temp1", "0"),
    ("timelimit", ""),
    ("utf8_enable", "0"),
    ("watervis", ""),
];

/// The settings of FTE's server that it declares `CVAR_ARCHIVE` (FTEBI-8.4). It declares `sv_progs`
/// so too. Ours is left out, because a game that the IDE starts is told its program each time.
const FTE_SAVED: [&str; 26] = [
    "cl_expsprite",
    "cl_model_bobbing",
    "cl_staticsounds",
    "mastervolume",
    "pr_ext_dp_qc_getsurface",
    "r_bluelight_colour",
    "r_brightlight_colour",
    "r_dimlight_colour",
    "r_explosionlight",
    "r_explosionlight_colour",
    "r_explosionlight_fade",
    "r_greenlight_colour",
    "r_redlight_colour",
    "r_rocketlight",
    "r_rocketlight_colour",
    "s_doppler",
    "s_doppler_max",
    "s_doppler_min",
    "s_localvolume",
    "saved1",
    "saved2",
    "saved3",
    "saved4",
    "savedgamecfg",
    "sv_nqplayerphysics",
    "temp1",
];

/// The settings of FTE's server that it declares `CVAR_SERVERINFO`: each is a key of the server's info
/// string, which the clients are told (FTEBI-34.14).
pub(crate) const FTE_SERVERINFO: [&str; 31] = [
    "coop",
    "deathmatch",
    "fraglimit",
    "hostname",
    "maxclients",
    "maxpitch",
    "maxspectators",
    "minpitch",
    "pm_airstep",
    "pm_autobunny",
    "pm_bunnyfriction",
    "pm_bunnyspeedcap",
    "pm_edgefriction",
    "pm_flyfriction",
    "pm_ktjump",
    "pm_pground",
    "pm_slidefix",
    "pm_slidyslopes",
    "pm_stepdown",
    "pm_stepheight",
    "pm_walljump",
    "pm_watersinkspeed",
    "samelevel",
    "skill",
    "spawn",
    "sv_cullentities_trace",
    "sv_cullplayers_trace",
    "sv_progs",
    "teamplay",
    "timelimit",
    "watervis",
];

/// The names of the settings that the host of `profile` keeps from one start to the next besides
/// those of its client.
pub(crate) const fn saved_settings(profile: GameProfile) -> &'static [&'static str] {
    if profile.starts_as_fte() {
        &FTE_SAVED
    } else {
        &[]
    }
}

/// Every setting the host of `profile` registers, with the default each is declared with: its own
/// engine's and its own client's first, so that a default of its own stands over the one it shares
/// (H2-25.15), then its server's and the client's (PHYS-12.1, VIEW-6.2, QW-14.9, H2-20.4).
pub(crate) fn registered_settings(
    profile: GameProfile,
) -> impl Iterator<Item = &'static (&'static str, &'static str)> {
    let game = profile.game();
    let engines: Settings = if profile.starts_as_fte() {
        &FTE_SETTINGS
    } else {
        &[]
    };
    let (client, own): (Settings, Settings) = match game {
        Game::Quake => (&QUAKE_VIEW_SETTINGS, &[]),
        Game::Hexen2 => (&QUAKE_VIEW_SETTINGS, &HEXEN2_CLIENT_SETTINGS),
        Game::QuakeWorld => (&QUAKEWORLD_CLIENT_SETTINGS, &[]),
    };
    engines
        .iter()
        .chain(own)
        .chain(server_settings(game))
        .chain(&CLIENT_SETTINGS)
        .chain(client)
}

impl World {
    /// A setting's value, `Cvar_VariableValue`: `None` for a name no one registered.
    #[must_use]
    pub fn setting(&self, name: &str) -> Option<f32> {
        self.server.builtins.engine().cvars.value(name)
    }

    /// A setting's text, `Cvar_VariableString`: `None` for a name no one registered.
    #[must_use]
    pub fn setting_text(&self, name: &str) -> Option<&str> {
        self.server.builtins.engine().cvars.text(name)
    }

    /// Every setting's name and text.
    pub fn settings(&self) -> impl Iterator<Item = (&str, &str)> {
        let settings = self.server.builtins.engine().cvars.all();
        settings
            .iter()
            .map(|setting| (setting.name(), setting.text()))
    }

    /// A setting's value as local client `id` has it: what its own console set, else the
    /// host's (NET-7.12).
    #[must_use]
    pub fn setting_of(&self, id: ClientId, name: &str) -> Option<f32> {
        self.own_setting(id, name)
            .map_or_else(|| self.setting(name), |text| Some(q_atof(text)))
    }

    /// A setting's text as local client `id` has it: what its own console set, else the host's
    /// (NET-7.12).
    #[must_use]
    pub fn setting_text_of(&self, id: ClientId, name: &str) -> Option<&str> {
        self.own_setting(id, name)
            .or_else(|| self.setting_text(name))
    }

    /// The text local client `id`'s own console set a setting to, `None` where it set none.
    fn own_setting(&self, id: ClientId, name: &str) -> Option<&str> {
        let console = self.local_consoles.get(&id)?;
        console.settings.get(name).map(String::as_str)
    }

    /// `Cvar_SetValue` as local client `id`'s own view of a setting writes it back: to its own
    /// where its console set one, else to the host's (NET-7.12).
    ///
    /// # Errors
    ///
    /// As [`World::set_setting`].
    pub fn set_setting_of(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
        name: &str,
        value: f32,
    ) -> Result<bool, WorldError> {
        let own = self
            .local_consoles
            .get_mut(&id)
            .and_then(|console| console.settings.get_mut(name));
        if let Some(own) = own {
            *own = format!("{value:.6}");
            return Ok(true);
        }
        self.set_setting(progs, name, value)
    }

    /// `Cvar_WriteVariables` (INPUT-4.1): each archived setting as "`<name> "<value>"`" and a
    /// line feed.
    #[must_use]
    pub fn archived_settings(&self) -> String {
        let engine = self.server.builtins.engine();
        let cvars = &engine.cvars;
        let quoted = |text: &str| {
            if self.profile().starts_as_fte() {
                // FTEBI-53.13: no text ends its line, or is more than one word.
                String::from_utf8_lossy(&engine.quoted(text.as_bytes())).into_owned()
            } else {
                format!("\"{text}\"")
            }
        };
        let own: &[&str] = match self.game() {
            Game::Quake => &[],
            Game::Hexen2 => &HEXEN2_ARCHIVED,
            Game::QuakeWorld => &QUAKEWORLD_ARCHIVED,
        };
        let listed = || ARCHIVED.iter().chain(own);
        let archived = listed().filter_map(|name| {
            let text = cvars.text(name)?;
            Some(format!("{name} {}\n", quoted(text)))
        });
        let saved = cvars.saved().iter();
        // FTEBI-53.11: `seta` makes the setting again when the host next starts.
        let saved = saved.filter(|name| !listed().any(|listed| listed == name));
        let saved = saved.filter_map(|name| {
            let text = cvars.text(name)?;
            Some(format!("seta {name} {}\n", quoted(text)))
        });
        archived.chain(saved).collect()
    }

    /// `Cvar_SetValue`: the setting `name` to `value`, written as C's `%f` writes it, through
    /// `Cvar_Set` (QW-9.4); false for a name no one registered.
    ///
    /// # Errors
    ///
    /// [`WorldError::Frame`] when a QuakeWorld serverinfo change does not fit the reliable
    /// datagram.
    pub fn set_setting(
        &mut self,
        progs: &Progs<'_>,
        name: &str,
        value: f32,
    ) -> Result<bool, WorldError> {
        self.cvar_set(progs, name, &format!("{value:.6}"))
    }

    /// `Cvar_Set`: the setting `name` to `value` (QW-9.4); false for a name no one registered.
    ///
    /// # Errors
    ///
    /// [`WorldError::Frame`] when a QuakeWorld serverinfo change does not fit the reliable
    /// datagram.
    pub fn cvar_set(
        &mut self,
        progs: &Progs<'_>,
        name: &str,
        value: &str,
    ) -> Result<bool, WorldError> {
        self.call(progs)
            .cvar_set(name, value)
            .map_err(WorldError::Frame)
    }
}

#[cfg(test)]
mod tests;

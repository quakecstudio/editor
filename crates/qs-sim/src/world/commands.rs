// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/host_cmd.c, Host_Changelevel_f

//! The commands the console does not carry out itself: a [`HostCommand`] is for the program that
//! runs the world, such as `map`, and a [`ClientCommand`] is for the player's own screen and keys,
//! such as `togglemenu`. The host takes both after each frame.

use super::World;
use crate::input::Button;

/// A command the progs leave for the host with `localcmd` or `changelevel`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostCommand {
    /// `changelevel <map>`: the next level (PHYS-10.4); in Hexen II `changelevel <map>
    /// [<spot>]`, a new unit, with the start spot it names (H2-16.6).
    Changelevel {
        /// The next level's map.
        map: String,
        /// Hexen II's start spot; `None` for none.
        spot: Option<String>,
    },
    /// Hexen II's `changelevel2 <map> [<spot>]`: a level of the same unit, whose state is
    /// kept (H2-16.6).
    Changelevel2 {
        /// The next level's map.
        map: String,
        /// The start spot; `None` for none.
        spot: Option<String>,
    },
    /// `restart`: this level again, as single player's `respawn` asks (PHYS-10.6); Hexen II's
    /// `restart restore` from the level's kept state (H2-16.6).
    Restart(RestartFrom),
    /// `map <map>`: a new game on the map, carrying nothing (PHYS-13.6).
    Map(String),
    /// `save <name>`: the game saved as `<name>.sav` (PHYS-10.5, PHYS-13.6).
    Save(String),
    /// `load <name>`: the game in `<name>.sav` loaded (PHYS-10.5, PHYS-13.6).
    Load(String),
    /// `quit`: the host stops.
    Quit,
}

impl core::fmt::Display for HostCommand {
    /// The command as the console reads it.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Changelevel { map, spot } => write_level(f, "changelevel", map, spot.as_deref()),
            Self::Changelevel2 { map, spot } => {
                write_level(f, "changelevel2", map, spot.as_deref())
            }
            Self::Restart(RestartFrom::Map) => f.write_str("restart"),
            Self::Restart(RestartFrom::Saved) => f.write_str("restart restore"),
            Self::Restart(RestartFrom::Spot(spot)) => {
                write_level(f, "changelevel", ".", Some(spot))
            }
            Self::Restart(RestartFrom::Players) => write_level(f, "changelevel", ".", Some(".")),
            Self::Map(map) => write!(f, "map {map}"),
            Self::Save(name) => write!(f, "save {name}"),
            Self::Load(name) => write!(f, "load {name}"),
            Self::Quit => f.write_str("quit"),
        }
    }
}

/// What `restart` starts the level from (PHYS-10.6, H2-16.6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RestartFrom {
    /// The map, spawned again.
    Map,
    /// Hexen II's `restart restore`: the level's kept state, `LoadGamestate (mapname,
    /// startspot, 3)`, or the map when there is none.
    Saved,
    /// FTE's `changelevel . <spot>`: the map, with the players at another start spot
    /// (FTEBI-33.9).
    Spot(String),
    /// FTE's `changelevel . .`: the map, with the players kept as they are now (FTEBI-50.5).
    Players,
}

/// A level command as the console reads it: its name, the map and a start spot if any.
fn write_level(
    f: &mut core::fmt::Formatter<'_>,
    command: &str,
    map: &str,
    spot: Option<&str>,
) -> core::fmt::Result {
    write!(f, "{command} {map}")?;
    match spot {
        Some(spot) => write!(f, " {spot}"),
        None => Ok(()),
    }
}

/// A command the client runs, not the server: id's `console.c` and `menu.c` register them
/// with the client's console (CON-6.1). The console hands them to the host in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClientCommand {
    /// `toggleconsole`, `Con_ToggleConsole_f`.
    ToggleConsole,
    /// `clear`, `Con_Clear_f`.
    Clear,
    /// `togglemenu`, `M_ToggleMenu_f`.
    ToggleMenu,
    /// `menu_main`, `M_Menu_Main_f`.
    MenuMain,
    /// `menu_singleplayer`, `M_Menu_SinglePlayer_f`.
    MenuSinglePlayer,
    /// `menu_load`, `M_Menu_Load_f`.
    MenuLoad,
    /// `menu_save`, `M_Menu_Save_f`.
    MenuSave,
    /// `menu_options`, `M_Menu_Options_f`.
    MenuOptions,
    /// `help`, `M_Menu_Help_f`.
    Help,
    /// `menu_quit`, `M_Menu_Quit_f`.
    MenuQuit,
    /// `menu_keys`, `M_Menu_Keys_f`.
    MenuKeys,
    /// Hexen II's `menu_class`, `M_Menu_Class2_f` (H2-27.5).
    MenuClass,
    /// `disconnect`, `CL_Disconnect_f`: the client disconnected and the server shut down
    /// (H2-27.15).
    Disconnect,
    /// `bind`, `Key_Bind_f`, with the command's words (INPUT-1.2).
    Bind(Vec<Vec<u8>>),
    /// `unbind`, `Key_Unbind_f`, with the command's words.
    Unbind(Vec<Vec<u8>>),
    /// `unbindall`, `Key_Unbindall_f`.
    UnbindAll,
    /// `impulse <n>`, `IN_Impulse`: `Q_atoi` of the word, as the byte the move sends.
    Impulse(u8),
    /// `+<button>`, `KeyDown`, with the key's number when a key sent it (INPUT-2.1).
    Press(Button, Option<i32>),
    /// `-<button>`, `KeyUp`, with the key's number when a key sent it.
    Release(Button, Option<i32>),
    /// `record <demoname> [<map> [cd track]]`, `CL_Record_f`, with the command's words
    /// (CLIENT-10.3).
    Record(Vec<Vec<u8>>),
    /// `stop`, `CL_Stop_f` (CLIENT-10.5).
    StopDemo,
    /// `playdemo <demoname>`, `CL_PlayDemo_f`, with the command's words (CLIENT-10.8).
    PlayDemo(Vec<Vec<u8>>),
    /// `timedemo <demoname>`, `CL_TimeDemo_f`, with the command's words (CLIENT-10.9).
    TimeDemo(Vec<Vec<u8>>),
    /// `startdemos <demoname>...`, `Host_Startdemos_f`, with the command's words
    /// (CLIENT-10.11).
    StartDemos(Vec<Vec<u8>>),
    /// `demos`, `Host_Demos_f` (CLIENT-10.12).
    DemoLoop,
    /// `stopdemo`, `Host_Stopdemo_f` (CLIENT-10.13).
    StopPlayback,
    /// `centerview`, `V_StartPitchDrift` (VIEW-2.1).
    CenterView,
    /// `bf`, `V_BonusFlash_f` (VIEW-4.2).
    BonusFlash,
    /// `v_cshift <r> <g> <b> <percent>`, `V_cshift_f`, with the command's words (VIEW-4.9).
    ColorShift(Vec<Vec<u8>>),
    /// `fog`, QuakeSpasm's `Fog_FogCommand_f`, with the command's words (REND-10.6).
    Fog(Vec<Vec<u8>>),
    /// `+showscores`, `Sbar_ShowScores` (HUD-1.1).
    ShowScores,
    /// `-showscores`, `Sbar_DontShowScores`.
    HideScores,
    /// QuakeWorld's `+showteamscores`, `Sbar_ShowTeamScores` (QW-16.8).
    ShowTeamScores,
    /// QuakeWorld's `-showteamscores`, `Sbar_DontShowTeamScores`.
    HideTeamScores,
    /// QuakeWorld's `snap`, `SCR_RSShot_f`: a picture of the screen uploaded to the server
    /// (QW-18.4).
    RemoteScreenshot,
    /// QuakeWorld's `nextul`, `CL_NextUpload` (QW-18.6).
    NextUpload,
    /// QuakeWorld's `stopul`, `CL_StopUpload` (QW-18.6).
    StopUpload,
    /// QuakeWorld's `skins`, `Skin_Skins_f` (QW-25.4).
    Skins,
    /// QuakeWorld's `allskins <name>`, `Skin_AllSkins_f`, with the command's words (QW-25.4).
    AllSkins(Vec<Vec<u8>>),
    /// QuakeWorld's `download <datafile>`, `CL_Download_f`, with the command's words
    /// (QW-24.5).
    Download(Vec<Vec<u8>>),
    /// QuakeWorld's `rerecord <demoname>`, `CL_ReRecord_f`, with the command's words (QW-26.4).
    ReRecord(Vec<Vec<u8>>),
    /// One of Hexen II's status bar commands, `Sbar_Init`'s (H2-23.8).
    Bar(BarCommand),
}

/// Hexen II's status bar commands, which `Sbar_Init` registers (H2-23.8), and the objectives
/// plaque's, which `CL_InitInput` does (H2-24.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarCommand {
    /// `+showinfo`, `ShowInfoDown_f`: the bar raised to its lower half.
    ShowInfo,
    /// `-showinfo`, `ShowInfoUp_f`.
    HideInfo,
    /// `+showdm`, `ShowDMDown_f`: the deathmatch or puzzle overlay.
    ShowDm,
    /// `-showdm`, `ShowDMUp_f`.
    HideDm,
    /// `invleft`, `InvLeft_f`.
    InvLeft,
    /// `invright`, `InvRight_f`.
    InvRight,
    /// `invuse`, `InvUse_f`.
    InvUse,
    /// `invdrop`, `InvDrop_f`.
    InvDrop,
    /// `invoff`, `InvOff_f`.
    InvOff,
    /// `toggle_dm`, `ToggleDM_f`.
    ToggleDm,
    /// `+infoplaque`, `IN_infoPlaqueDown`: the mission pack's objectives shown.
    ShowObjectives,
    /// `-infoplaque`, `IN_infoPlaqueUp`.
    HideObjectives,
}

impl ClientCommand {
    /// Every client command with its name, as the client registers it.
    pub const ALL: [(&'static str, Self); 16] = [
        ("toggleconsole", Self::ToggleConsole),
        ("clear", Self::Clear),
        ("togglemenu", Self::ToggleMenu),
        ("menu_main", Self::MenuMain),
        ("menu_singleplayer", Self::MenuSinglePlayer),
        ("menu_load", Self::MenuLoad),
        ("menu_save", Self::MenuSave),
        ("menu_options", Self::MenuOptions),
        ("help", Self::Help),
        ("menu_quit", Self::MenuQuit),
        ("menu_keys", Self::MenuKeys),
        ("disconnect", Self::Disconnect),
        ("centerview", Self::CenterView),
        ("bf", Self::BonusFlash),
        ("+showscores", Self::ShowScores),
        ("-showscores", Self::HideScores),
    ];

    /// The client commands Hexen II's `Sbar_Init` adds to Quake's, in its order (H2-23.8), and
    /// `M_Init`'s `menu_class` (H2-27.5).
    pub const HEXEN2: [(&'static str, Self); 13] = [
        ("+showinfo", Self::Bar(BarCommand::ShowInfo)),
        ("-showinfo", Self::Bar(BarCommand::HideInfo)),
        ("+showdm", Self::Bar(BarCommand::ShowDm)),
        ("-showdm", Self::Bar(BarCommand::HideDm)),
        ("invleft", Self::Bar(BarCommand::InvLeft)),
        ("invright", Self::Bar(BarCommand::InvRight)),
        ("invuse", Self::Bar(BarCommand::InvUse)),
        ("invdrop", Self::Bar(BarCommand::InvDrop)),
        ("invoff", Self::Bar(BarCommand::InvOff)),
        ("toggle_dm", Self::Bar(BarCommand::ToggleDm)),
        ("+infoplaque", Self::Bar(BarCommand::ShowObjectives)),
        ("-infoplaque", Self::Bar(BarCommand::HideObjectives)),
        ("menu_class", Self::MenuClass),
    ];

    /// The client commands QuakeWorld's `Sbar_Init`, `SCR_Init` and `CL_Init` add to Quake's
    /// (QW-16.8, QW-18.1, QW-25.4).
    pub const QUAKEWORLD: [(&'static str, Self); 6] = [
        ("+showteamscores", Self::ShowTeamScores),
        ("-showteamscores", Self::HideTeamScores),
        ("snap", Self::RemoteScreenshot),
        ("nextul", Self::NextUpload),
        ("stopul", Self::StopUpload),
        ("skins", Self::Skins),
    ];
}

impl World {
    /// The command for the host the console met in the last frame's `Cbuf_Execute`, from the
    /// player or the progs' `localcmd` (PHYS-13.6): `changelevel <map>`, which
    /// `Host_Changelevel_f` takes only with exactly one argument (PHYS-10.4) but Hexen II's
    /// with a start spot, Hexen II's `changelevel2` (H2-16.6), `restart` (PHYS-10.6), `map`,
    /// `save`, `load` or `quit`. It is taken once.
    pub fn take_host_command(&mut self) -> Option<HostCommand> {
        self.pending_host.take()
    }

    /// The client's commands the console met since the last call, in order (CON-6.1).
    pub fn take_client_commands(&mut self) -> Vec<ClientCommand> {
        core::mem::take(&mut self.client_commands)
    }
}

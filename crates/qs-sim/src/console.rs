// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2002-2009 John Fitzgibbons and others
// Copyright (C) 2007-2008 Kristian Duske
// Copyright (C) 2010-2014 QuakeSpasm developers
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/cmd.c, Cbuf_Execute, Cbuf_InsertText, Cmd_ExecuteString, Cmd_Wait_f, Cmd_Echo_f, Cmd_Alias_f, Cmd_Exec_f, Cmd_StuffCmds_f, Cmd_ForwardToServer
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/cvar.c, Cvar_Command, Cvar_SetValue
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/host_cmd.c, Host_Status_f, Host_Version_f, Host_Name_f, Host_Color_f, Host_PreSpawn_f, Host_Spawn_f, Host_Begin_f, Host_Map_f, Host_Changelevel_f, Host_Restart_f, Host_Savegame_f, Host_Loadgame_f, Host_Quit_f
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_edict.c, ED_Print, ED_PrintEdicts, ED_PrintEdict_f, ED_Count, PR_ValueString
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_exec.c, PR_Profile_f
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/common.c, COM_Path_f
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/gl_screen.c, SCR_SizeUp_f, SCR_SizeDown_f
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/cmd.c, Cmd_List_f, Cmd_AddCommand
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/sv_main.c, SV_Protocol_f
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/host_cmd.c, Host_Changelevel_f, Host_Changelevel2_f, Host_Restart_f, Host_Savegame_f
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/cmd.c, Cmd_StuffCmds_f

//! The console (PHYS-13): id's command buffer and `Cmd_ExecuteString` for text from the console
//! or the progs' `localcmd`, with one table of commands: `cmd.c`'s, the settings, the commands
//! a client's console forwards to the server, the host's, and the debug prints.

use std::collections::BTreeMap;

use qc_builtins::engine_state::EngineProfile;
use qc_progs::{Game, Progs};
use qc_types::{DefType, Etype, Slot};
use qc_vm::convert::float_to_int;
use qs_bytes::stdio::format_f;

use crate::clients::{ClientId, SlotKind};
use crate::input::Button;
use crate::offsets::FieldOffset;
use crate::physics::MoveType;
use crate::protocol::ProtocolVersion;
use crate::settings::{MAX_EDICTS, QUAKEWORLD_SERVER_SETTINGS, registered_settings};
use crate::spawn::{ParseRules, Parser, Token};
use crate::user_commands::{COLOR_MASK, COLOR_ROW, ClassRequest, MAX_COLOR, Words, atoi, tokenize};
use crate::world::quakeworld::operator::USERINFO_SETTINGS;
use crate::world::{ClientCommand, HostCommand, RawState as _, RestartFrom, World, WorldError};

/// `VERSION` (`WinQuake/quakedef.h`), which `version` and `status` print.
pub(crate) const VERSION: &str = "1.09";

/// Whose console runs the buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ConsoleKind {
    /// The host's: the operator's, and the first player's but for QuakeWorld's stuffed text.
    Host,
    /// A local client's own: another local player's, or the first player's stuffed text under
    /// QuakeWorld, where the client is not the server and has none of its commands (QW-15.7).
    Client,
    /// A bot's, which has no screen: what it prints goes nowhere (BOT-1.8).
    Bot,
}

/// Another local player's console (NET-7.12), as each local client of id's engine is a host
/// with its own `Cbuf`.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct LocalConsole {
    /// The text waiting to run, `Cbuf`'s.
    pub(crate) buffer: Vec<u8>,
    /// The client's commands its lines met, oldest first.
    pub(crate) commands: Vec<ClientCommand>,
    /// The settings its lines set, by name, over the host's.
    pub(crate) settings: BTreeMap<String, String>,
    /// The aliases its lines made, newest first, over the host's.
    pub(crate) aliases: Vec<(String, String)>,
}

/// `SCR_SizeUp_f`'s and `SCR_SizeDown_f`'s step of `viewsize` (VIEW-6.5).
const VIEWSIZE_STEP: f32 = 10.0;
/// What `Max_Edicts_f` prints while a map runs (NET-6.12).
const MAX_EDICTS_LATER: &str =
    "Changes to max_edicts will not take effect until the next time a map is loaded.\n";
/// `MAX_ALIAS_NAME` (`WinQuake/cmd.c`).
const MAX_ALIAS_NAME: usize = 32;

/// The command line's words after the program's name, `com_argv[1..]`, whose `+` commands
/// `stuffcmds` runs (PHYS-13.13, H2-26.7).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommandLine(Vec<String>);

impl CommandLine {
    /// The command line of `words`, in order.
    #[must_use]
    pub const fn new(words: Vec<String>) -> Self {
        Self(words)
    }

    /// The text `Cmd_StuffCmds_f` puts before the buffer for `game`, empty for none.
    fn commands(&self, game: Game) -> Vec<u8> {
        match game {
            Game::Quake | Game::QuakeWorld => self.id_commands(),
            Game::Hexen2 => self.hexen2_commands(),
        }
    }

    /// id's: the words joined by spaces, and from each `+` to the next `+` or `-` character,
    /// or the end, a line (PHYS-13.13).
    fn id_commands(&self) -> Vec<u8> {
        let text = self.0.join(" ");
        let mut build = Vec::new();
        let mut rest = text.as_bytes();
        while let Some(plus) = rest.iter().position(|&c| c == b'+') {
            let after = rest.get(plus.saturating_add(1)..).unwrap_or_default();
            let end = after
                .iter()
                .position(|&c| c == b'+' || c == b'-')
                .unwrap_or(after.len());
            build.extend_from_slice(after.get(..end).unwrap_or_default());
            build.push(b'\n');
            rest = after.get(end..).unwrap_or_default();
        }
        build
    }

    /// uHexen2's: each word starting with `+` without it, then each word after it up to the
    /// next starting with `+` or `-`, separated by spaces, a line each (H2-26.7).
    fn hexen2_commands(&self) -> Vec<u8> {
        let mut text = Vec::new();
        let mut words = self.0.iter().peekable();
        while let Some(word) = words.next() {
            let Some(command) = word.strip_prefix('+') else {
                continue;
            };
            if !text.is_empty() {
                text.push(b' ');
            }
            text.extend_from_slice(command.as_bytes());
            while let Some(argument) = words.next_if(|next| !next.starts_with(['+', '-'])) {
                text.push(b' ');
                text.extend_from_slice(argument.as_bytes());
            }
            text.push(b'\n');
        }
        text
    }
}

/// The commands a client's console sends on to the server, `Cmd_ForwardToServer` from a
/// command run with `cmd_source == src_command` (PHYS-13.4).
const FORWARDED: [&str; 11] = [
    "god", "notarget", "fly", "noclip", "give", "kill", "pause", "say", "say_team", "tell", "ping",
];

/// Every command [`World::execute_console`] runs, its own and the forwarded ones, in name
/// order, for completion (CON-4.3).
const COMMANDS: [&str; 43] = [
    "addbot",
    "alias",
    "begin",
    "changelevel",
    "cmd",
    "cmdlist",
    "color",
    "echo",
    "edict",
    "edictcount",
    "edicts",
    "exec",
    "fly",
    "give",
    "god",
    "kick",
    "kill",
    "load",
    "map",
    "maxplayers",
    "name",
    "noclip",
    "notarget",
    "path",
    "pause",
    "ping",
    "prespawn",
    "profile",
    "quit",
    "removebot",
    "restart",
    "save",
    "say",
    "say_team",
    "sizedown",
    "sizeup",
    "spawn",
    "status",
    "stuffcmds",
    "sv_protocol",
    "tell",
    "version",
    "wait",
];

/// A count one more, as `ED_Count`'s `++`, which an edict count cannot overflow.
const fn add_one(count: usize) -> usize {
    count.saturating_add(1)
}

/// A client command made from the words it was given.
type WordCommand = fn(Vec<Vec<u8>>) -> ClientCommand;

/// QuakeWorld's client commands that take their words: `allskins` (QW-25.4), `download`
/// (QW-24.5) and `rerecord` (QW-26.4).
const QUAKEWORLD_WORD_COMMANDS: [(&str, WordCommand); 3] = [
    ("allskins", ClientCommand::AllSkins),
    ("download", ClientCommand::Download),
    ("rerecord", ClientCommand::ReRecord),
];

/// The commands QuakeWorld's console runs besides [`COMMANDS`]: the server's
/// `SV_InitOperatorCommands` and `SV_InitLocal`'s IP filters (QW-15.7, QW-20, QW-22, QW-23),
/// and the client's `rcon` and `packet` (QW-21.14), `allskins` (QW-25.4), `download`
/// (QW-24.5) and `rerecord` (QW-26.4).
const QUAKEWORLD_COMMANDS: [&str; 22] = [
    "addip",
    "allskins",
    "download",
    "floodprot",
    "floodprotmsg",
    "fraglogfile",
    "gamedir",
    "heartbeat",
    "listip",
    "localinfo",
    "logfile",
    "packet",
    "rcon",
    "removeip",
    "rerecord",
    "serverinfo",
    "setmaster",
    "snap",
    "snapall",
    "sv_gamedir",
    "user",
    "writeip",
];

/// Every command's name `game`'s console runs, the server's and the client's (CON-6.1), in
/// `strcmp` order, as QuakeSpasm's `Cmd_AddCommand` keeps its list, each once.
pub(crate) fn command_names(game: Game) -> Vec<String> {
    let own: &[&str] = match game {
        Game::Quake => &[],
        // H2-16.6: Hexen II's own level command.
        Game::Hexen2 => &["changelevel2", "playerclass"],
        Game::QuakeWorld => &QUAKEWORLD_COMMANDS,
    };
    let client_world = match game {
        Game::Quake => &[][..],
        Game::Hexen2 => &ClientCommand::HEXEN2[..],
        Game::QuakeWorld => &ClientCommand::QUAKEWORLD[..],
    };
    let mut names: Vec<String> = COMMANDS
        .iter()
        .chain(ClientCommand::ALL.iter().map(|(name, _)| name))
        .chain(client_world.iter().map(|(name, _)| name))
        .chain(&KEY_COMMANDS)
        .chain(&DEMO_COMMANDS)
        .chain(own)
        .map(|name| (*name).to_owned())
        .collect();
    let buttons = match game {
        Game::Quake | Game::QuakeWorld => &[][..],
        Game::Hexen2 => &Button::HEXEN2[..],
    };
    for (button, _) in Button::ALL.iter().chain(buttons) {
        names.push(format!("+{button}"));
        names.push(format!("-{button}"));
    }
    names.sort_unstable();
    names.dedup();
    names
}

/// A name the console takes (CON-4.3): a command, or a setting with the default it is
/// declared with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConsoleName {
    /// A command, the server's or the client's.
    Command(String),
    /// A setting.
    Setting {
        /// Its name.
        name: &'static str,
        /// The value id declares it with.
        default: &'static str,
    },
}

impl ConsoleName {
    /// The commands whose word after them is a level's name (`Host_Map_f`,
    /// `Host_Changelevel_f`, Hexen II's `Host_Changelevel2_f`).
    pub const LEVEL_COMMANDS: [&'static str; 3] = ["map", "changelevel", "changelevel2"];

    /// Every command `game`'s console runs in name order, then every setting its host
    /// registers in name order: the order Tab completes in (CON-4.3). QuakeWorld's settings
    /// are its server's, the client's, its own client's and its userinfo's (QW-15.9).
    #[must_use]
    pub fn of(game: Game) -> Vec<Self> {
        let userinfo: &[(&str, &str)] = match game {
            Game::Quake | Game::Hexen2 => &[],
            Game::QuakeWorld => &USERINFO_SETTINGS,
        };
        let mut settings: Vec<(&'static str, &'static str)> =
            registered_settings(game).chain(userinfo).copied().collect();
        settings.sort_by_key(|&(name, _)| name);
        settings.dedup_by_key(|(name, _)| *name);
        command_names(game)
            .into_iter()
            .map(Self::Command)
            .chain(
                settings
                    .into_iter()
                    .map(|(name, default)| Self::Setting { name, default }),
            )
            .collect()
    }

    /// The name typed.
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::Command(name) => name,
            Self::Setting { name, default: _ } => name,
        }
    }
}

/// The client's commands that take words: `keys.c`'s and `cl_input.c`'s (INPUT-1.2, INPUT-2.1),
/// `view.c`'s `v_cshift` (VIEW-4.9) and QuakeSpasm's `gl_fog.c`'s `fog` (REND-10.6).
const KEY_COMMANDS: [&str; 6] = ["bind", "unbind", "unbindall", "impulse", "v_cshift", "fog"];

/// The client's commands of `cl_demo.c`, and the demo loop's of `host_cmd.c` (CLIENT-10).
const DEMO_COMMANDS: [&str; 7] = [
    "demos",
    "playdemo",
    "record",
    "startdemos",
    "stop",
    "stopdemo",
    "timedemo",
];

impl Words {
    /// `KeyDown` or `KeyUp` of the button of `buttons` that `name` names after its `+` or
    /// `-`, for the key "`c = Cmd_Argv(1); if (c[0]) k = atoi(c); else k = -1;`".
    fn button_command(&self, name: &str, buttons: &[(&str, Button)]) -> Option<ClientCommand> {
        let key = self
            .argv
            .get(1)
            .filter(|word| !word.is_empty())
            .map(|word| atoi(word));
        let named = |rest: &str| buttons.iter().find(|(n, _)| *n == rest).map(|(_, b)| *b);
        if let Some(button) = name.strip_prefix('+').and_then(named) {
            return Some(ClientCommand::Press(button, key));
        }
        name.strip_prefix('-')
            .and_then(named)
            .map(|button| ClientCommand::Release(button, key))
    }

    /// The client's command `name` with these words, when it is one (CON-6.5, INPUT-1.2, INPUT-2.1,
    /// CLIENT-10).
    fn client_command(&self, name: &str) -> Option<ClientCommand> {
        if let Some((_, command)) = ClientCommand::ALL.iter().find(|(n, _)| *n == name) {
            return Some(command.clone());
        }
        if let Some(command) = self.button_command(name, &Button::ALL) {
            return Some(command);
        }
        match name {
            "bind" => Some(ClientCommand::Bind(self.argv.clone())),
            "unbind" => Some(ClientCommand::Unbind(self.argv.clone())),
            "unbindall" => Some(ClientCommand::UnbindAll),
            "record" => Some(ClientCommand::Record(self.argv.clone())),
            "stop" => Some(ClientCommand::StopDemo),
            "playdemo" => Some(ClientCommand::PlayDemo(self.argv.clone())),
            "timedemo" => Some(ClientCommand::TimeDemo(self.argv.clone())),
            "startdemos" => Some(ClientCommand::StartDemos(self.argv.clone())),
            "demos" => Some(ClientCommand::DemoLoop),
            "stopdemo" => Some(ClientCommand::StopPlayback),
            "v_cshift" => Some(ClientCommand::ColorShift(self.argv.clone())),
            "fog" => Some(ClientCommand::Fog(self.argv.clone())),
            "impulse" => {
                let n = self.argv.get(1).map_or(0, |word| atoi(word));
                Some(ClientCommand::Impulse(n.to_le_bytes()[0]))
            }
            _ => None,
        }
    }
}

/// `newName[15] = 0`: a name's most characters (PHYS-11.7).
const NAME_LENGTH: usize = 15;
/// `ED_Print`'s column for a field's value (PHYS-13.7).
const EDICT_NAME_COLUMN: usize = 15;
/// `PR_Profile_f`'s lines: the ten functions run most (PHYS-13.7).
const PROFILE_LINES: usize = 10;

/// What `Cmd_ForwardToServer` sends: the command's name and its arguments, or for `cmd` the
/// arguments alone (PHYS-13.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Forward {
    /// The name, a space and the arguments.
    Named,
    /// The arguments alone.
    Args,
}

/// What a line of the buffer leaves the rest of the buffer to do.
pub(crate) enum Flow {
    /// Go on with the next line.
    Next,
    /// `wait`: the rest waits for the next frame (PHYS-13.12).
    Wait,
    /// A command the host carries out stops the buffer until it has (PHYS-13.6).
    Host(HostCommand),
}

/// `Cbuf_Execute`'s next line of `text` and the rest: up to a line feed, or a `;` outside a
/// quoted string, counting quotes from the start of the line (PHYS-13.1).
#[must_use]
pub fn next_line(text: &[u8]) -> (&[u8], &[u8]) {
    let mut quotes = 0_u32;
    for (i, &c) in text.iter().enumerate() {
        if c == b'"' {
            quotes = quotes.wrapping_add(1);
        }
        if (quotes & 1 == 0 && c == b';') || c == b'\n' {
            let line = text.get(..i).unwrap_or_default();
            let rest = text.get(i.saturating_add(1)..).unwrap_or_default();
            return (line, rest);
        }
    }
    (text, &[])
}

/// C's `%5.1f`, as `PR_ValueString` prints a float.
fn float_text(value: f32) -> String {
    if value.is_nan() {
        return "  nan".to_owned();
    }
    format!("{value:5.1}")
}

impl World {
    /// Hexen II's status bar command `name` (H2-23.8), or its `+crouch` and `-crouch`
    /// (H2-17.7), for a world of Hexen II's.
    fn hexen2_client_command(&self, name: &str, words: &Words) -> Option<ClientCommand> {
        match self.game() {
            qc_progs::Game::Quake | qc_progs::Game::QuakeWorld => {
                return None;
            }
            qc_progs::Game::Hexen2 => {}
        }
        ClientCommand::HEXEN2
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, command)| command.clone())
            .or_else(|| words.button_command(name, &Button::HEXEN2))
    }

    /// Text for the console's buffer, `Cbuf_AddText`: run by the next
    /// [`World::execute_console`].
    pub fn console(&mut self, text: &str) {
        self.server
            .builtins
            .engine_mut()
            .command_buffer
            .extend_from_slice(text.as_bytes());
    }

    /// `Cmd_CompleteCommand`, then `Cvar_CompleteVariable`: the first command, else the first
    /// setting, whose name starts with `partial`, in name order; none for an empty `partial`
    /// (CON-4.3).
    #[must_use]
    pub fn complete(&self, partial: &str) -> Option<String> {
        if partial.is_empty() {
            return None;
        }
        ConsoleName::of(self.game())
            .into_iter()
            .find(|name| name.name().starts_with(partial))
            .map(|name| name.name().to_owned())
    }

    /// The lines the console printed since the last call, each without its line feed; text
    /// after the last line feed waits for the rest of its line.
    pub fn take_console_output(&mut self) -> Vec<Vec<u8>> {
        let Some(last) = self.server.console_out.iter().rposition(|&c| c == b'\n') else {
            return Vec::new();
        };
        let rest = self.server.console_out.split_off(last.saturating_add(1));
        let done = core::mem::replace(&mut self.server.console_out, rest);
        done.split(|&c| c == b'\n')
            .take(done.iter().map(|&c| usize::from(c == b'\n')).sum::<usize>())
            .map(<[u8]>::to_vec)
            .collect()
    }

    /// `line` run at once on local client `id`'s own console (NET-7.12), after what its
    /// buffer held: a command it forwards goes to `id`'s slot, the client's commands it meets
    /// wait for [`World::take_client_commands_of`], and what a `wait` leaves runs on the same
    /// console in the next frame. The first client's console is the host's, as
    /// [`World::console`] and [`World::execute_console`] run it.
    pub fn execute_console_as(&mut self, progs: &Progs<'_>, id: ClientId, line: &str) {
        if id == ClientId::FIRST {
            self.console(line);
            self.console("\n");
            self.execute_console(progs);
            return;
        }
        let console = self.local_consoles.entry(id).or_default();
        console.buffer.extend_from_slice(line.as_bytes());
        console.buffer.push(b'\n');
        self.execute_local_console(progs, id);
    }

    /// `Cbuf_AddText` of what local client `id` was sent in an `svc_stufftext` (CLIENT-1.8,
    /// QW-15.10): added to its own console's buffer, the host's for the first unless a bot the
    /// host drives is in its slot (BOT-1.8), which runs it at the start of the next frame.
    pub fn stuff_text(&mut self, id: ClientId, text: &[u8]) {
        if id == ClientId::FIRST
            && self.slot_kind(id) != Some(SlotKind::HostBot)
            && match self.game() {
                qc_progs::Game::Quake => true,
                qc_progs::Game::QuakeWorld | qc_progs::Game::Hexen2 => false,
            }
        {
            self.server
                .builtins
                .engine_mut()
                .command_buffer
                .extend_from_slice(text);
            return;
        }
        self.local_consoles
            .entry(id)
            .or_default()
            .buffer
            .extend_from_slice(text);
    }

    /// `Cbuf_Execute` on every console the host keeps: the host's, then each other local
    /// player's with text waiting (NET-7.12), a bot's taking first what the server stuffed into
    /// it (BOT-1.8).
    pub(crate) fn execute_consoles(&mut self, progs: &Progs<'_>) {
        self.execute_console(progs);
        let stuffed: Vec<ClientId> = self
            .server
            .clients
            .iter()
            .filter(|(_, slot)| !slot.stuffed.is_empty())
            .map(|(id, _)| id)
            .collect();
        for id in stuffed {
            let text = self
                .server
                .clients
                .get_mut(id)
                .map_or_default(|slot| core::mem::take(&mut slot.stuffed));
            self.stuff_text(id, &text);
        }
        self.execute_local_consoles(progs);
    }

    /// `Cbuf_Execute` on each other local player's console with text waiting (NET-7.12).
    fn execute_local_consoles(&mut self, progs: &Progs<'_>) {
        let waiting: Vec<ClientId> = self
            .local_consoles
            .iter()
            .filter(|(_, console)| !console.buffer.is_empty())
            .map(|(id, _)| *id)
            .collect();
        for id in waiting {
            self.execute_local_console(progs, id);
        }
    }

    /// `Cbuf_Execute` on local client `id`'s console: its buffer and its client's commands
    /// stand in for the host's while it runs, then go back to it.
    fn execute_local_console(&mut self, progs: &Progs<'_>, id: ClientId) {
        let console = self.local_consoles.entry(id).or_default();
        let buffer = core::mem::take(&mut console.buffer);
        let commands = core::mem::take(&mut console.commands);
        let host_buffer = core::mem::replace(
            &mut self.server.builtins.engine_mut().command_buffer,
            buffer,
        );
        let host_commands = core::mem::replace(&mut self.client_commands, commands);
        let kind = if self.slot_kind(id) == Some(SlotKind::HostBot) {
            ConsoleKind::Bot
        } else {
            ConsoleKind::Client
        };
        self.console_client = id;
        self.console_kind = kind;
        self.execute_console(progs);
        self.console_client = ClientId::FIRST;
        self.console_kind = ConsoleKind::Host;
        let buffer = core::mem::replace(
            &mut self.server.builtins.engine_mut().command_buffer,
            host_buffer,
        );
        let mut commands = core::mem::replace(&mut self.client_commands, host_commands);
        match kind {
            // BOT-1.8: a bot's mind sends its moves, so the client's commands it meets go
            // nowhere.
            ConsoleKind::Bot => commands.clear(),
            // QW-15.10: the first player's are the host's, whichever console met them.
            ConsoleKind::Client if id == ClientId::FIRST => {
                self.client_commands.append(&mut commands);
            }
            ConsoleKind::Client | ConsoleKind::Host => {}
        }
        let console = self.local_consoles.entry(id).or_default();
        console.buffer = buffer;
        console.commands = commands;
    }

    /// The running console's own settings and aliases (NET-7.12): another local player's or a
    /// bot's; `None` for the host's and the first player's, which are the host's.
    fn own_console(&mut self) -> Option<&mut LocalConsole> {
        match self.console_kind {
            ConsoleKind::Host => None,
            ConsoleKind::Client if self.console_client == ClientId::FIRST => None,
            ConsoleKind::Client | ConsoleKind::Bot => {
                Some(self.local_consoles.entry(self.console_client).or_default())
            }
        }
    }

    /// `Cvar_Set` from the running console: in its own settings when it has them, else the
    /// host's, whose overflow it reports (QW-9.4).
    fn set_from_console(&mut self, progs: &Progs<'_>, name: &str, value: String) {
        if let Some(console) = self.own_console() {
            console.settings.insert(name.to_owned(), value);
            return;
        }
        if let Err(WorldError::Frame(error)) = self.cvar_set(progs, name, &value) {
            self.print(format!("{}\n", error.message()));
        }
    }

    /// The client's commands local client `id`'s console met since the last call, in order
    /// (CON-6.1, NET-7.12): the host's, [`World::take_client_commands`], for the first.
    pub fn take_client_commands_of(&mut self, id: ClientId) -> Vec<ClientCommand> {
        if id == ClientId::FIRST {
            return self.take_client_commands();
        }
        self.local_consoles
            .get_mut(&id)
            .map_or_default(|console| core::mem::take(&mut console.commands))
    }

    /// `Cbuf_Execute` (PHYS-13.1): runs the buffer's lines in order until it is empty, a `wait`
    /// leaves the rest for the next frame, or a host command waits for the host (PHYS-13.6).
    pub fn execute_console(&mut self, progs: &Progs<'_>) {
        // PHYS-13.6: the rest waits until the host has carried out the command before it.
        if self.pending_host.is_some() {
            return;
        }
        loop {
            let buffer = core::mem::take(&mut self.server.builtins.engine_mut().command_buffer);
            if buffer.is_empty() {
                return;
            }
            let (line, rest) = next_line(&buffer);
            let line = line.to_vec();
            self.server.builtins.engine_mut().command_buffer = rest.to_vec();
            match self.execute_line(progs, &line) {
                Flow::Next => {}
                Flow::Wait => return,
                Flow::Host(command) => {
                    self.pending_host = Some(command);
                    return;
                }
            }
        }
    }

    /// QuakeSpasm's `Cmd_List_f` (CON-6.2): each command whose name starts with the first
    /// argument, case-sensitively, in name order, then the count.
    fn cmdlist(&mut self, words: &Words) {
        let partial = words
            .argv
            .get(1)
            .map(|w| String::from_utf8_lossy(w).into_owned());
        let mut count = 0_usize;
        for name in command_names(self.game()) {
            if partial
                .as_ref()
                .is_some_and(|p| !name.starts_with(p.as_str()))
            {
                continue;
            }
            self.print(format!("   {name}\n"));
            count = count.saturating_add(1);
        }
        match partial {
            Some(partial) => self.print(format!("{count} commands beginning with \"{partial}\"\n")),
            None => self.print(format!("{count} commands\n")),
        }
    }

    /// `Con_Printf`.
    pub(crate) fn print(&mut self, text: impl AsRef<[u8]>) {
        match self.console_kind {
            ConsoleKind::Host => {
                // QW-21.3: an `rcon`'s prints go back to the address it came from.
                if self.server.quakeworld.print_to_packet(text.as_ref()) {
                    return;
                }
                self.server.console_out.extend_from_slice(text.as_ref());
                // QW-20.5: the server's `Con_Printf` echoed to `qconsole.log` while it is open.
                let qw = &self.server.quakeworld;
                qw.log.echo(&qw.files, text.as_ref());
            }
            ConsoleKind::Client => {
                self.server.console_out.extend_from_slice(text.as_ref());
            }
            // BOT-1.8: only what the console itself prints; the server's prints are kept.
            ConsoleKind::Bot => {}
        }
    }

    /// `Cmd_ExecuteString (text, src_command)` (PHYS-13.1): the first word, ASCII
    /// case-insensitively, a command, else an alias, else a setting, else unknown.
    #[expect(
        clippy::too_many_lines,
        reason = "one match arm per console command, as the engine's command table, reads best \
                  whole"
    )]
    pub(crate) fn execute_line(&mut self, progs: &Progs<'_>, line: &[u8]) -> Flow {
        let words = tokenize(line, ParseRules::of(self.game()));
        let Some(first) = words.argv.first().cloned() else {
            return Flow::Next;
        };
        let name = String::from_utf8_lossy(&first).to_ascii_lowercase();
        let arg = |n: usize| {
            words
                .argv
                .get(n)
                .map_or_default(|w| String::from_utf8_lossy(w).into_owned())
        };
        let is_done = match self.console_kind {
            ConsoleKind::Host => self.does_console_command(progs, &words, line),
            ConsoleKind::Client | ConsoleKind::Bot => false,
        };
        if is_done {
            return Flow::Next;
        }
        // QW-15.7: QuakeWorld's operator commands come before Quake's of the same name, on the
        // host's console only: a client has none of the server's, and forwards `serverinfo`,
        // `Cmd_AddCommand ("serverinfo", NULL);`.
        match self.game() {
            qc_progs::Game::QuakeWorld => {
                match self.console_kind {
                    // QW-22.1: `SV_Map_f`, which keeps the clients over the level change.
                    ConsoleKind::Host if name == "map" => {
                        return self.map_quake_world(progs, &words);
                    }
                    // QW-23.7: `SV_Quit_f`'s final message and shutdown, then `Sys_Quit`.
                    ConsoleKind::Host if name == "quit" => {
                        if let Err(WorldError::Frame(error)) = self.quit_quake_world(progs) {
                            self.print(format!("{}\n", error.message()));
                        }
                        return Flow::Host(HostCommand::Quit);
                    }
                    ConsoleKind::Host => match self.quake_world_operator(progs, &name, &words) {
                        Ok(true) => return Flow::Next,
                        Ok(false) => {}
                        // QW-9.4: a serverinfo change's overflow, which the console reports.
                        Err(error) => {
                            if let WorldError::Frame(error) = error {
                                self.print(format!("{}\n", error.message()));
                            }
                            return Flow::Next;
                        }
                    },
                    ConsoleKind::Client | ConsoleKind::Bot if name == "serverinfo" => {
                        self.forward(&words, Forward::Named);
                        return Flow::Next;
                    }
                    ConsoleKind::Client | ConsoleKind::Bot => {}
                }
                // QW-21.14: the client's own out-of-band commands, from its address.
                match name.as_str() {
                    "rcon" => {
                        self.rcon_quakeworld(&words);
                        return Flow::Next;
                    }
                    "packet" => {
                        self.packet_quakeworld(&words);
                        return Flow::Next;
                    }
                    _ => {}
                }
                // QW-24.5, QW-25.4, QW-26.4: the client's commands that take words.
                let taking = QUAKEWORLD_WORD_COMMANDS.iter().find(|(n, _)| *n == name);
                if let Some((_, command)) = taking {
                    self.client_commands.push(command(words.argv.clone()));
                    return Flow::Next;
                }
                if let Some((_, command)) =
                    ClientCommand::QUAKEWORLD.iter().find(|(n, _)| *n == name)
                {
                    self.client_commands.push(command.clone());
                    return Flow::Next;
                }
            }
            qc_progs::Game::Quake | qc_progs::Game::Hexen2 => {}
        }
        // H2-23.8: Hexen II's status bar commands besides the client's.
        if let Some(command) = self
            .hexen2_client_command(&name, &words)
            .or_else(|| words.client_command(&name))
        {
            self.client_commands.push(command);
            return Flow::Next;
        }
        // QW-15.9: QuakeWorld's client keeps these in its userinfo; on the host's console a
        // name the server registers too, `password`, is the server's.
        let userinfo_setting = match self.game() {
            Game::QuakeWorld => {
                USERINFO_SETTINGS
                    .iter()
                    .any(|(setting, _)| *setting == name)
                    && !(self.console_kind == ConsoleKind::Host
                        && QUAKEWORLD_SERVER_SETTINGS
                            .iter()
                            .any(|(server, _)| *server == name))
            }
            Game::Quake | Game::Hexen2 => false,
        };
        // H2-16.6: Hexen II's level commands take a start spot after the map.
        let hexen2_levels = match self.game() {
            Game::Hexen2 => true,
            Game::Quake | Game::QuakeWorld => false,
        };
        match name.as_str() {
            _ if userinfo_setting => {
                self.userinfo_setting_quakeworld(self.console_client, &words);
            }
            "wait" => return Flow::Wait,
            "cmdlist" => self.cmdlist(&words),
            "echo" => self.echo(&words),
            "alias" => self.alias(&words),
            "exec" => self.exec(&words),
            // PHYS-13.13: QuakeWorld's has no usage check; uHexen2's neither (H2-26.7).
            "stuffcmds" => match self.game() {
                Game::Quake if words.argv.len() != 1 => {
                    self.print("stuffcmds : execute command line parameters\n");
                }
                Game::Quake | Game::QuakeWorld | Game::Hexen2 => {
                    let text = self.command_line.commands(self.game());
                    if !text.is_empty() {
                        self.insert_text(&text);
                    }
                }
            },
            "cmd" => self.cmd(&words),
            "name" => self.name(&words),
            "color" => match self.game() {
                Game::QuakeWorld => self.color_quake_world(self.console_client, &words),
                Game::Quake | Game::Hexen2 => self.color(&words),
            },
            "playerclass" if self.game().has_player_classes() => self.player_class(&words),
            "status" => self.status(progs),
            "kick" => {
                // A `ClientDisconnect` that stops is reported where the command was typed.
                if let Err(error) = self.console_kick(progs, &words) {
                    self.print(format!("{}\n", error.message()));
                }
            }
            "maxplayers" => self.maxplayers_command(&words),
            "addbot" => self.addbot_command(progs, &words),
            "removebot" => self.removebot_command(progs, &words),
            "version" => {
                self.print(format!("Version {VERSION}\n"));
                self.print(format!(
                    "Exe: QuakeC Studio {}\n",
                    env!("CARGO_PKG_VERSION")
                ));
            }
            "prespawn" | "spawn" | "begin" => {
                self.print(format!("{name} is not valid from the console\n"));
            }
            "map" if words.argv.len() >= 2 => return Flow::Host(HostCommand::Map(arg(1))),
            "map" => {}
            "changelevel" | "changelevel2" | "restart" | "save" if hexen2_levels => {
                return self.hexen2_level_command(&name, &words);
            }
            "changelevel" if words.argv.len() == 2 => {
                return Flow::Host(HostCommand::Changelevel {
                    map: arg(1),
                    spot: None,
                });
            }
            // FTEBI-33.8: FTEQW's takes a start spot in every game.
            "changelevel" if words.argv.len() == 3 && self.takes_start_spot() => {
                return Flow::Host(HostCommand::Changelevel {
                    map: arg(1),
                    spot: Some(arg(2)),
                });
            }
            "changelevel" => {
                self.print("changelevel <levelname> : continue game on a new level\n");
            }
            "restart" => return Flow::Host(HostCommand::Restart(RestartFrom::Map)),
            "save" if words.argv.len() == 2 && arg(1).contains("..") => {
                self.print("Relative pathnames are not allowed.\n");
            }
            "save" if words.argv.len() == 2 => return Flow::Host(HostCommand::Save(arg(1))),
            "save" => self.print("save <savename> : save a game\n"),
            "load" if words.argv.len() == 2 => return Flow::Host(HostCommand::Load(arg(1))),
            "load" => self.print("load <savename> : load a game\n"),
            "quit" => return Flow::Host(HostCommand::Quit),
            "edict" => self.print_edict_command(progs, &words),
            "edicts" => {
                let count = self.num_edicts();
                self.print(format!("{count} entities\n"));
                for n in 0..count {
                    self.print_edict(progs, n);
                }
            }
            "edictcount" => self.edict_count(),
            "profile" => self.profile(progs),
            "path" => self.path(),
            "sv_protocol" => self.sv_protocol(&words),
            // VIEW-6.5: `SCR_SizeUp_f` and `SCR_SizeDown_f`.
            "sizeup" => self.size_view(progs, VIEWSIZE_STEP),
            "sizedown" => self.size_view(progs, -VIEWSIZE_STEP),
            forwarded if FORWARDED.contains(&forwarded) => self.forward(&words, Forward::Named),
            _ => self.alias_or_setting(progs, &words, line, &first),
        }
        Flow::Next
    }

    /// QuakeSpasm's `SV_Protocol_f` (NET-6.11): with no argument the protocol; with one, its
    /// `atoi` when it is 15, 666 or 999, the next map's protocol, else the three it may be.
    fn sv_protocol(&mut self, words: &Words) {
        match words.argv.as_slice() {
            [_] => self.print(format!(
                "\"sv_protocol\" is \"{}\"\n",
                self.protocol.number()
            )),
            [_, value] => match ProtocolVersion::from_number(atoi(value)) {
                None => self.print(format!(
                    "sv_protocol must be {} or {} or {}\n",
                    ProtocolVersion::NetQuake.number(),
                    ProtocolVersion::FitzQuake.number(),
                    ProtocolVersion::Rmq.number()
                )),
                Some(version) => {
                    self.protocol = version;
                    if self.server.builtins.engine().server_active {
                        self.print("changes will not take effect until the next level load.\n");
                    }
                }
            },
            _ => self.print("usage: sv_protocol <protocol>\n"),
        }
    }

    /// `Cmd_Echo_f`: each argument and a space, then a line feed.
    fn echo(&mut self, words: &Words) {
        let mut text = Vec::new();
        for word in words.argv.iter().skip(1) {
            text.extend_from_slice(word);
            text.push(b' ');
        }
        text.push(b'\n');
        self.print(text);
    }

    /// `Cmd_Alias_f` (PHYS-13.12): with no name the list; else the alias's text is each
    /// argument after the name and a space, then a line feed.
    fn alias(&mut self, words: &Words) {
        let Some(name) = words.argv.get(1) else {
            self.print("Current alias commands:\n");
            let mut list = self
                .own_console()
                .map_or_default(|console| console.aliases.clone());
            for (name, value) in &self.server.aliases {
                if list.iter().all(|(own, _)| own != name) {
                    list.push((name.clone(), value.clone()));
                }
            }
            for (name, value) in list {
                self.print(format!("{name} : {value}\n"));
            }
            return;
        };
        let name = String::from_utf8_lossy(name).into_owned();
        if name.len() >= MAX_ALIAS_NAME {
            self.print("Alias name is too long\n");
            return;
        }
        let mut value = String::new();
        for word in words.argv.iter().skip(2) {
            value.push_str(&String::from_utf8_lossy(word));
            value.push(' ');
        }
        value.push('\n');
        // A new alias goes first in the list, as id's `cmd_alias` puts it.
        let aliases = match self.own_console() {
            Some(console) => &mut console.aliases,
            None => &mut self.server.aliases,
        };
        match aliases.iter_mut().find(|(n, _)| *n == name) {
            Some(entry) => entry.1 = value,
            None => aliases.insert(0, (name, value)),
        }
    }

    /// `Cmd_Exec_f` (PHYS-13.12): the file's text goes before the rest of the buffer.
    fn exec(&mut self, words: &Words) {
        let [_, file] = words.argv.as_slice() else {
            self.print("exec <filename> : execute a script file\n");
            return;
        };
        let file = String::from_utf8_lossy(file).into_owned();
        let Some(text) = (self.server.files)(&file) else {
            self.print(format!("couldn't exec {file}\n"));
            return;
        };
        if self.warns() {
            self.print(format!("execing {file}\n"));
        }
        self.insert_text(&text);
    }

    /// Whether the console says what it runs and what it cannot: always in Quake; in
    /// QuakeWorld "`cl_warncmd.value || developer.value`" (QW-15.11).
    fn warns(&self) -> bool {
        match self.game() {
            qc_progs::Game::Quake | qc_progs::Game::Hexen2 => true,
            qc_progs::Game::QuakeWorld => {
                let cvars = &self.server.builtins.engine().cvars;
                let on = |name| cvars.value(name).is_some_and(|value| value != 0.0);
                on("cl_warncmd") || on("developer")
            }
        }
    }

    /// `Cbuf_InsertText`: `text` before the rest of the buffer.
    fn insert_text(&mut self, text: &[u8]) {
        let buffer = &mut self.server.builtins.engine_mut().command_buffer;
        let rest = core::mem::take(buffer);
        buffer.extend_from_slice(text);
        buffer.extend_from_slice(&rest);
    }

    /// An alias (`Cbuf_InsertText` of its text), else a setting (`Cvar_Command`), else
    /// "Unknown command" (PHYS-13.3).
    fn alias_or_setting(&mut self, progs: &Progs<'_>, words: &Words, line: &[u8], first: &[u8]) {
        let name = String::from_utf8_lossy(first).into_owned();
        let find = |aliases: &[(String, String)]| {
            aliases
                .iter()
                .find(|(alias, _)| alias.eq_ignore_ascii_case(&name))
                .map(|(_, value)| value.clone())
        };
        let own = self.own_console();
        let own_alias = own.as_ref().and_then(|console| find(&console.aliases));
        let own_text = own.and_then(|console| console.settings.get(&name).cloned());
        if let Some(value) = own_alias.or_else(|| find(&self.server.aliases)) {
            self.insert_text(value.as_bytes());
            return;
        }
        let cvars = &self.server.builtins.engine().cvars;
        let Some(text) = own_text.or_else(|| cvars.text(&name).map(str::to_owned)) else {
            let is_done = match self.console_kind {
                ConsoleKind::Host => self.program_does(progs, line),
                ConsoleKind::Client | ConsoleKind::Bot => false,
            };
            if !is_done && self.warns() {
                self.print(format!("Unknown command \"{name}\"\n"));
            }
            return;
        };
        match words.argv.get(1) {
            None => self.print(format!("\"{name}\" is \"{text}\"\n")),
            Some(value) => {
                let value = String::from_utf8_lossy(value).into_owned();
                let changed = value != text;
                self.set_from_console(progs, &name, value);
                // NET-6.12: `Max_Edicts_f`, which a set that changes the value calls.
                if name == MAX_EDICTS && changed && self.server.builtins.engine().server_active {
                    self.print(MAX_EDICTS_LATER);
                }
            }
        }
    }

    /// `Cmd_ForwardToServer` (PHYS-13.4): the command's name unless it is `cmd`, a space, and
    /// the rest of the line or a line feed, sent as the client's string command.
    fn forward(&mut self, words: &Words, form: Forward) {
        let args = (words.argv.len() > 1).then_some(words.args.as_slice());
        self.forward_args(words, form, args);
    }

    /// `cmd`, `Cmd_ForwardToServer_f` (PHYS-13.4): the arguments forwarded; for QuakeWorld,
    /// once connected, a first argument `snap` in any case runs the client's own `snap`
    /// instead, `Cbuf_InsertText ("snap\n");` (QW-18.1).
    fn cmd(&mut self, words: &Words) {
        let snap = words
            .argv
            .get(1)
            .is_some_and(|word| word.eq_ignore_ascii_case(b"snap"));
        if snap
            && match self.game() {
                qc_progs::Game::QuakeWorld => true,
                qc_progs::Game::Quake | qc_progs::Game::Hexen2 => false,
            }
            && self.server.clients.is_active(self.console_client)
        {
            self.client_commands.push(ClientCommand::RemoteScreenshot);
            return;
        }
        self.forward(words, Forward::Args);
    }

    /// [`World::forward`] with `args` as `Cmd_Args`, `None` for a command alone.
    fn forward_args(&mut self, words: &Words, form: Forward, args: Option<&[u8]>) {
        let name = words.argv.first().cloned().unwrap_or_default();
        let client = self.console_client;
        if !self.server.clients.is_active(client) {
            self.print(format!(
                "Can't \"{}\", not connected\n",
                String::from_utf8_lossy(&name)
            ));
            return;
        }
        let mut text = Vec::new();
        if form == Forward::Named {
            text.extend_from_slice(&name);
            text.push(b' ');
        }
        match args {
            Some(args) => text.extend_from_slice(args),
            None => text.push(b'\n'),
        }
        if let Some(slot) = self.server.clients.get_mut(client) {
            slot.commands.push(text);
        }
    }

    /// `Host_Name_f` from the console (PHYS-13.4): with no argument it prints `_cl_name`; else
    /// the one argument, or the whole rest of the line, cut to 15 bytes, becomes `_cl_name`
    /// unless it already is, and goes on to the server when connected.
    fn name(&mut self, words: &Words) {
        // NET-7.12: another local player's name is its own, sent on as it is typed; the
        // host's `_cl_name` is the first player's.
        if self.console_client != ClientId::FIRST {
            if words.argv.len() > 1 {
                self.forward(words, Forward::Named);
            }
            return;
        }
        let cvars = &self.server.builtins.engine().cvars;
        let current = cvars.text("_cl_name").unwrap_or_default().to_owned();
        let new = match words.argv.as_slice() {
            [_] => {
                self.print(format!("\"name\" is \"{current}\"\n"));
                return;
            }
            [_, one] => one.clone(),
            _ => words.args.clone(),
        };
        // `newName[15] = 0`, which writes into `Cmd_Args` when the name is the rest of the
        // line, so only then does the server get the cut name.
        let cut = new
            .get(..NAME_LENGTH)
            .map_or_else(|| new.clone(), <[u8]>::to_vec);
        let cut_text = String::from_utf8_lossy(&cut).into_owned();
        if cut_text == current {
            return;
        }
        self.server
            .builtins
            .engine_mut()
            .cvars
            .set("_cl_name", &cut_text);
        let args = match words.argv.len() {
            2 => words.args.clone(),
            _ => cut,
        };
        if self.server.clients.is_active(ClientId::FIRST) {
            self.forward_args(words, Forward::Named, Some(&args));
        }
    }

    /// `Host_Color_f` from the console (PHYS-13.4): with no argument it prints `_cl_color` as
    /// its two colours; else each colour is `atoi`, its low four bits, at most 13, and
    /// `top * 16 + bottom` becomes `_cl_color`, which goes on to the server when connected.
    fn color(&mut self, words: &Words) {
        // NET-7.12: another local player's colours are its own, as for `name`.
        if self.console_client != ClientId::FIRST {
            if words.argv.len() > 1 {
                self.forward(words, Forward::Named);
            }
            return;
        }
        let colour = |word: Option<&Vec<u8>>| {
            let value = word.map_or(0, |w| atoi(w)) & COLOR_MASK;
            value.min(MAX_COLOR)
        };
        let (top, bottom) = match words.argv.as_slice() {
            [_] => {
                let value = self
                    .server
                    .builtins
                    .engine()
                    .cvars
                    .value("_cl_color")
                    .unwrap_or(0.0);
                let value = float_to_int(value);
                self.print(format!(
                    "\"color\" is \"{} {}\"\ncolor <0-13> [0-13]\n",
                    value >> 4,
                    value & 15
                ));
                return;
            }
            [_, both] => (colour(Some(both)), colour(Some(both))),
            [_, top, bottom, ..] => (colour(Some(top)), colour(Some(bottom))),
            [] => return,
        };
        let player_colour = top.wrapping_mul(COLOR_ROW).wrapping_add(bottom);
        // `Cvar_SetValue`: the value printed with `%f`.
        self.server
            .builtins
            .engine_mut()
            .cvars
            .set("_cl_color", &format!("{player_colour}.000000"));
        if self.server.clients.is_active(ClientId::FIRST) {
            self.forward(words, Forward::Named);
        }
    }

    /// H2-13.18: Hexen II's `Host_Class_f` typed at the console, `cmd_source == src_command`:
    /// read as from a client (H2-13.6); a class taken is `_cl_playerclass` by
    /// `Cvar_SetValue`, the progs' `cl_playerclass` while the server is active, and is
    /// forwarded to the server once connected. Another local player's is forwarded as typed.
    fn player_class(&mut self, words: &Words) {
        if self.console_client != ClientId::FIRST {
            if words.argv.len() > 1 {
                self.forward(words, Forward::Named);
            }
            return;
        }
        let engine = self.server.builtins.engine();
        let active = engine.server_active;
        let request = ClassRequest::read(
            words,
            self.server.messages.hexen2.mission_pack,
            active.then_some(self.server.messages.crc.header),
        );
        match request {
            ClassRequest::Show => {
                let current = engine.cvars.value("_cl_playerclass").unwrap_or(0.0);
                self.print(ClassRequest::shown(current));
            }
            ClassRequest::Refused(line) => self.print(line),
            ClassRequest::Class(class) => {
                self.server
                    .builtins
                    .engine_mut()
                    .cvars
                    .set("_cl_playerclass", &format_f(f64::from(class)));
                if active {
                    self.set_global("cl_playerclass", Slot::from_f32(class));
                }
                if self.server.clients.is_active(ClientId::FIRST) {
                    self.forward(words, Forward::Named);
                }
            }
        }
    }

    /// `SCR_SizeUp_f` and `SCR_SizeDown_f` (VIEW-6.5): "`Cvar_SetValue ("viewsize",
    /// scr_viewsize.value+10);`", or `-10`, which the client bounds when it next builds its
    /// view (VIEW-6.1).
    fn size_view(&mut self, progs: &Progs<'_>, step: f32) {
        let size = self
            .setting_of(self.console_client, "viewsize")
            .unwrap_or(0.0);
        self.set_from_console(progs, "viewsize", format!("{:.6}", size + step));
    }

    /// `Host_Status_f` on the server's console (PHYS-13.10, NET-7.6).
    fn status(&mut self, progs: &Progs<'_>) {
        for line in self.status_lines(progs) {
            self.print(line);
        }
    }

    /// Whether `changelevel` of a Quake game takes the name of a start spot after the map's.
    fn takes_start_spot(&self) -> bool {
        match self.server.builtins.engine().profile {
            EngineProfile::Fteqw => true,
            EngineProfile::Id | EngineProfile::VkQuake => false,
        }
    }

    /// `MaxPlayers_f` (NET-7.1): with no argument the slots; with one, "maxplayers can not be
    /// changed while a server is running.", as a world is one; the host chooses the slots
    /// before the map loads ([`crate::LoadOptions::maxplayers`]).
    fn maxplayers_command(&mut self, words: &Words) {
        if words.argv.len() == 2 {
            self.print("maxplayers can not be changed while a server is running.\n");
        } else {
            let max = self.maxplayers().get();
            self.print(format!("\"maxplayers\" is \"{max}\"\n"));
        }
    }

    /// Hexen II's `Host_Savegame_f` name checks (H2-16.8), and its `Host_Changelevel_f`,
    /// `Host_Changelevel2_f` and `Host_Restart_f` (H2-16.6):
    /// `changelevel` and `changelevel2` take the map and, after it, a start spot, and print
    /// their use with no map; `restart restore`, the word in any case, restores the level's
    /// kept state, any other `restart` spawns the map.
    fn hexen2_level_command(&mut self, name: &str, words: &Words) -> Flow {
        let word = |n: usize| {
            words
                .argv
                .get(n)
                .map(|w| String::from_utf8_lossy(w).into_owned())
        };
        let restore = words.argv.len() == 2
            && words
                .argv
                .get(1)
                .is_some_and(|w| w.eq_ignore_ascii_case(b"restore"));
        match (name, word(1)) {
            // H2-16.8: `if (*p == '.' || strstr(p, ".."))`.
            ("save", Some(save)) if words.argv.len() == 2 => {
                if save.starts_with('.') || save.contains("..") {
                    self.print("Invalid save name.\n");
                    Flow::Next
                } else {
                    Flow::Host(HostCommand::Save(save))
                }
            }
            ("save", _) => {
                self.print("save <savename> : save a game\n");
                Flow::Next
            }
            ("restart", _) if restore => Flow::Host(HostCommand::Restart(RestartFrom::Saved)),
            ("restart", _) => Flow::Host(HostCommand::Restart(RestartFrom::Map)),
            ("changelevel2", Some(map)) => {
                Flow::Host(HostCommand::Changelevel2 { map, spot: word(2) })
            }
            ("changelevel2", None) => {
                self.print("changelevel2 <levelname> : continue game on a new level in the unit\n");
                Flow::Next
            }
            (_, Some(map)) => Flow::Host(HostCommand::Changelevel { map, spot: word(2) }),
            (_, None) => {
                self.print("changelevel <levelname> : continue game on a new level\n");
                Flow::Next
            }
        }
    }

    /// `edict <n>`, `ED_PrintEdict_f` (PHYS-13.7).
    fn print_edict_command(&mut self, progs: &Progs<'_>, words: &Words) {
        let n = words.argv.get(1).map_or(0, |w| atoi(w));
        match usize::try_from(n) {
            Ok(n) if n < self.num_edicts() => self.print_edict(progs, n),
            _ => self.print("Bad edict number\n"),
        }
    }

    /// `ED_Print` (PHYS-13.7): `FREE`, or the edict's number and each field whose slots are
    /// not all zero, its name padded to 15 and its `PR_ValueString`.
    fn print_edict(&mut self, progs: &Progs<'_>, n: usize) {
        if !self.in_use(n) {
            self.print("FREE\n");
            return;
        }
        self.print(format!("\nEDICT {n}:\n"));
        let defs: Vec<_> = progs.field_defs().iter().skip(1).collect();
        for def in defs {
            let Some(name) = progs.string(def.s_name).map(<[u8]>::to_vec) else {
                continue;
            };
            // "skip _x, _y, _z vars": any name whose second last byte is `_`.
            if name.len() >= 2 && name.get(name.len().saturating_sub(2)) == Some(&b'_') {
                continue;
            }
            let size = match def.def_type() {
                DefType::Known(Etype::Vector) => Etype::Vector.slot_count(),
                _ => 1,
            };
            let first = usize::try_from(def.ofs).unwrap_or(usize::MAX);
            let slots: Vec<Slot> = (0..size)
                .map(|i| self.slot_of(n, FieldOffset::new(first.saturating_add(i))))
                .collect();
            if slots.iter().all(|s| s.as_i32() == 0) {
                continue;
            }
            let mut line = name;
            while line.len() < EDICT_NAME_COLUMN {
                line.push(b' ');
            }
            line.extend_from_slice(&self.value_string(progs, def.def_type(), &slots));
            line.push(b'\n');
            self.print(line);
        }
    }

    /// `PR_ValueString` (PHYS-13.7).
    fn value_string(&self, progs: &Progs<'_>, def_type: DefType, slots: &[Slot]) -> Vec<u8> {
        let first = slots.first().copied().unwrap_or(Slot::ZERO);
        let name_of = |offset: i32| progs.string(offset).map_or_default(<[u8]>::to_vec);
        match def_type {
            DefType::Known(Etype::String) => self.string_value(progs, first).unwrap_or_default(),
            DefType::Known(Etype::Entity) => format!("entity {}", self.entity(first)).into_bytes(),
            DefType::Known(Etype::Function) => {
                let mut text = usize::try_from(first.as_i32())
                    .ok()
                    .and_then(|i| progs.functions().get(i))
                    .map_or_default(|f| name_of(f.s_name));
                text.extend_from_slice(b"()");
                text
            }
            DefType::Known(Etype::Field) => {
                let mut text = b".".to_vec();
                text.extend(
                    u32::try_from(first.as_i32())
                        .ok()
                        .and_then(|ofs| progs.ed_field_at_ofs(ofs))
                        .map_or_default(|d| name_of(d.s_name)),
                );
                text
            }
            DefType::Known(Etype::Void) => b"void".to_vec(),
            DefType::Known(Etype::Float) => float_text(first.as_f32()).into_bytes(),
            DefType::Known(Etype::Vector) => {
                let parts: Vec<String> = slots.iter().map(|s| float_text(s.as_f32())).collect();
                format!("'{}'", parts.join(" ")).into_bytes()
            }
            DefType::Known(Etype::Pointer) => b"pointer".to_vec(),
            DefType::Unknown(raw) => format!("bad type {raw}").into_bytes(),
        }
    }

    /// `ED_Count` (PHYS-13.7).
    fn edict_count(&mut self) {
        let total = self.num_edicts();
        let (mut active, mut models, mut solid, mut step) = (0, 0, 0, 0);
        for n in 0..total {
            if !self.in_use(n) {
                continue;
            }
            active = add_one(active);
            if self.field(n, "solid").as_f32() != 0.0 {
                solid = add_one(solid);
            }
            if self.field(n, "model").as_i32() != 0 {
                models = add_one(models);
            }
            // PHYS-13.7: id's exact movetype comparison.
            if MoveType::from_float(self.field(n, "movetype").as_f32()) == MoveType::Step {
                step = add_one(step);
            }
        }
        for (label, count) in [
            ("num_edicts", total),
            ("active    ", active),
            ("view      ", models),
            ("touch     ", solid),
            ("step      ", step),
        ] {
            self.print(format!("{label}:{count:3}\n"));
        }
    }

    /// `PR_Profile_f` (PHYS-13.7): the ten functions that ran the most statements since the
    /// last, most first, each `%7i` and its name; every count is then 0.
    fn profile(&mut self, progs: &Progs<'_>) {
        let mut counts: Vec<(u64, usize)> = self
            .server
            .profile
            .iter()
            .enumerate()
            .filter(|&(_, &count)| count > 0)
            .map(|(index, &count)| (count, index))
            .collect();
        // id picks the greatest each time, the first of equals by index.
        counts.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        for &(count, index) in counts.iter().take(PROFILE_LINES) {
            let name = progs
                .functions()
                .get(index)
                .and_then(|f| progs.string(f.s_name))
                .map_or_default(|n| String::from_utf8_lossy(n).into_owned());
            self.print(format!("{count:7} {name}\n"));
        }
        self.server.profile.iter_mut().for_each(|c| *c = 0);
    }

    /// `COM_Path_f` (PHYS-13.7): the search path the host gave, most important first.
    fn path(&mut self) {
        self.print("Current search path:\n");
        let lines: Vec<String> = self.search_path.iter().map(|p| format!("{p}\n")).collect();
        for line in lines {
            self.print(line);
        }
    }
}

/// `Cbuf_Execute`'s commands in `text`: split at a line end, or at a `;` outside quotes
/// ("don't break if inside a quoted string") (PHYS-10.4).
fn commands(text: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut line = Vec::new();
    let mut quoted = false;
    for &c in text {
        if c == b'"' {
            quoted = !quoted;
        }
        if c == b'\n' || (c == b';' && !quoted) {
            out.push(core::mem::take(&mut line));
            quoted = false;
        } else {
            line.push(c);
        }
    }
    out.push(line);
    out
}

/// The commands of console text with their words: `Cbuf_Execute`'s commands, each split
/// as `Cmd_TokenizeString` splits it with `COM_Parse`; a command with no words, which
/// `Cmd_ExecuteString` skips, is left out.
#[must_use]
pub fn command_words(text: &[u8]) -> Vec<Vec<Vec<u8>>> {
    commands(text)
        .into_iter()
        .map(|command| {
            let mut parser = Parser::new(&command, ParseRules::Quake);
            let mut words = Vec::new();
            while let Token::Word(word) = parser.next_token() {
                words.push(word);
            }
            words
        })
        .filter(|words| !words.is_empty())
        .collect()
}

#[cfg(test)]
mod tests;

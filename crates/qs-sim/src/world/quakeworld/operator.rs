// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_ccmds.c, SV_SetPlayer, SV_Serverinfo_f, SV_Localinfo_f, SV_User_f, SV_Gamedir, SV_Gamedir_f
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/common.c, COM_Gamedir
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cl_main.c, CL_Color_f
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cvar.c, Cvar_Command, Cvar_Set

//! QuakeWorld's operator commands for its info strings and its game directory
//! (`docs/spec/quakeworld.md`, QW-15): `serverinfo`, `localinfo`, `user`, `gamedir` and
//! `sv_gamedir`, and QW-18's `snap` and `snapall`, which the server's console runs before Quake's commands of the same names;
//! and the client's `color` and userinfo settings, which a local player's console runs as
//! QuakeWorld's client does.

use qc_builtins::info::{HighChars, InfoRefusal, InfoString, InfoTable, MAX_INFO_STRING};
use qc_progs::Progs;
use qs_vfs::{QW_GAMENAME, is_single_filename};

use super::{World, WorldError};
use crate::clients::ClientId;
use crate::spawn::ParseRules;
use crate::user_commands::{COLOR_MASK, MAX_COLOR, Words, atoi, tokenize};

/// `Cmd_Argc() == 1`: the command alone.
const ALONE: usize = 1;
/// `SV_User_f`'s words, `if (Cmd_Argc() != 2)`.
const USER_WORDS: usize = 2;
/// `Cmd_Argv(1)[0] == '*'`: a key the server keeps for itself.
const STAR: u8 = b'*';

/// The userinfo keys `CL_Color_f` sets, top then bottom.
const COLOR_KEYS: [&[u8]; 2] = [b"topcolor", b"bottomcolor"];

/// The client's settings registered with `info` set in `cl_main.c`, which `Cvar_Set` also
/// sets in the client's userinfo, each with the default it is declared with.
pub(crate) const USERINFO_SETTINGS: [(&str, &str); 10] = [
    ("password", ""),
    ("spectator", ""),
    ("name", "unnamed"),
    ("team", ""),
    ("skin", ""),
    ("topcolor", "0"),
    ("bottomcolor", "0"),
    ("rate", "2500"),
    ("noaim", "0"),
    ("msg", "1"),
];

/// QuakeWorld's game directory as the server's console sets it (QW-15.2, QW-15.3): `com_basedir`;
/// `gamedirfile`, the name `COM_Gamedir` last took; `com_gamedir`'s directory under the base,
/// which `gamedir` prints; and the directory the search path has after `id1` and `qw`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GameDir {
    /// `com_basedir`, the host's base directory.
    pub(crate) basedir: String,
    /// `gamedirfile`, which `COM_Gamedir` compares a new name with.
    file: String,
    /// `com_gamedir`'s directory under the base: `qw`, or the last name other than `id1` and
    /// `qw` `COM_Gamedir` took, which a later `id1` or `qw` leaves as it is.
    shown: String,
    /// The directory the search path has after `id1` and `qw`, `None` for neither.
    added: Option<String>,
}

impl Default for GameDir {
    /// `COM_InitFilesystem`'s: `id1` then `qw` added, so both names are `qw`.
    fn default() -> Self {
        Self {
            basedir: String::new(),
            file: QW_GAMENAME.to_owned(),
            shown: QW_GAMENAME.to_owned(),
            added: None,
        }
    }
}

impl GameDir {
    /// The same game directory under the base directory `basedir`.
    pub(crate) fn under(self, basedir: String) -> Self {
        Self { basedir, ..self }
    }

    /// `com_gamedir`, which `gamedir` prints: the base directory and the directory under it.
    pub(super) fn path(&self) -> String {
        format!("{}/{}", self.basedir, self.shown)
    }

    /// `gamedirfile`, the name `COM_Gamedir` last took, under which `snap` writes (QW-18.2).
    pub(crate) fn file(&self) -> &str {
        &self.file
    }

    /// The game directory the host adds to the next level's search path after `id1` and `qw`;
    /// `None` when there is none (QW-15.2).
    pub(crate) fn added(&self) -> Option<&str> {
        self.added.as_deref()
    }

    /// `COM_Gamedir (dir)` for a single file name: nothing for the name already in use; else
    /// the name kept and the search path back to `id1` and `qw`, then for any name but `id1`
    /// and `qw` its directory added and `com_gamedir` set to it (QW-15.2).
    fn com_gamedir(&mut self, dir: &str) {
        if self.file == dir {
            return;
        }
        dir.clone_into(&mut self.file);
        self.added = None;
        if dir == qs_vfs::FS_GAMENAME || dir == QW_GAMENAME {
            return;
        }
        dir.clone_into(&mut self.shown);
        self.added = Some(dir.to_owned());
    }
}

#[cfg(test)]
mod tests;

impl World {
    /// Runs `words` as QuakeWorld's operator command `name` when it is one of QW-15's; false
    /// when it is not, for Quake's console table to run it (QW-15.3 to QW-15.7).
    ///
    /// # Errors
    ///
    /// [`WorldError::Frame`] when a serverinfo change does not fit the reliable datagram.
    pub(crate) fn quake_world_operator(
        &mut self,
        progs: &Progs<'_>,
        name: &str,
        words: &Words,
    ) -> Result<bool, WorldError> {
        match name {
            "serverinfo" => self.serverinfo_operator(progs, words)?,
            "localinfo" => self.localinfo_operator(progs, words)?,
            "user" => self.user_operator(progs, words)?,
            "gamedir" => self.gamedir_operator(words),
            "sv_gamedir" => self.sv_gamedir_operator(words),
            "snap" => self.snap_operator(progs, words)?,
            "snapall" => self.snapall_operator(progs)?,
            "logfile" => self.logfile_operator(),
            "fraglogfile" => self.fraglogfile_operator(),
            _ => return self.admin_operator(progs, name, words),
        }
        Ok(true)
    }

    /// `SV_Serverinfo_f` (QW-15.5): the serverinfo printed, or a key set in it, a setting of the
    /// same name given the value too, and the change sent to every client.
    fn serverinfo_operator(&mut self, progs: &Progs<'_>, words: &Words) -> Result<(), WorldError> {
        if words.argv.len() == ALONE {
            self.print("Server info settings:\n");
            return self.info_print(progs, InfoTable::Server);
        }
        let [_, key, value] = words.argv.as_slice() else {
            self.print("usage: serverinfo [ <key> <value> ]\n");
            return Ok(());
        };
        if key.first() == Some(&STAR) {
            self.print("Star variables cannot be changed.\n");
            return Ok(());
        }
        self.set_info(InfoTable::Server, key, value);
        let name = String::from_utf8_lossy(key).into_owned();
        let text = String::from_utf8_lossy(value).into_owned();
        let engine = self.server.builtins.engine_mut();
        // "if this is a cvar, change it too": its string replaced, which `SV_CheckVars` sees.
        let _existed = engine.cvars.set(&name, &text);
        engine.sync_info_buffers();
        self.call(progs)
            .send_server_info_change(key, value)
            .map_err(WorldError::Frame)
    }

    /// `SV_Localinfo_f` (QW-15.6): the localinfo printed, or a key set in it.
    fn localinfo_operator(&mut self, progs: &Progs<'_>, words: &Words) -> Result<(), WorldError> {
        if words.argv.len() == ALONE {
            self.print("Local info settings:\n");
            return self.info_print(progs, InfoTable::Local);
        }
        let [_, key, value] = words.argv.as_slice() else {
            self.print("usage: localinfo [ <key> <value> ]\n");
            return Ok(());
        };
        if key.first() == Some(&STAR) {
            self.print("Star variables cannot be changed.\n");
            return Ok(());
        }
        self.set_info(InfoTable::Local, key, value);
        self.server.builtins.engine_mut().sync_info_buffers();
        Ok(())
    }

    /// `Info_SetValueForKey` of `key` and `value` in `table`, a refusal printed as id's prints
    /// it.
    fn set_info(&mut self, table: InfoTable, key: &[u8], value: &[u8]) {
        let cvars = &mut self.server.builtins.engine_mut().cvars;
        let high = cvars.high_chars();
        let set = cvars.info_mut().set_value_for_key(table, key, value, high);
        if let Err(refusal) = set {
            self.print(InfoRefusal::message(refusal));
        }
    }

    /// `SV_User_f` (QW-15.7): the userinfo of the client in use whose `userid` is the argument,
    /// `SV_SetPlayer`'s, printed.
    fn user_operator(&mut self, progs: &Progs<'_>, words: &Words) -> Result<(), WorldError> {
        if words.argv.len() != USER_WORDS {
            self.print("Usage: info <userid>\n");
            return Ok(());
        }
        let Some(id) = self.set_player(words) else {
            return Ok(());
        };
        self.info_print(progs, InfoTable::User(id.info_slot()))
    }

    /// `SV_Gamedir_f` (QW-15.3): the game directory printed, or `COM_Gamedir` of a single file
    /// name and the serverinfo's `*gamedir` set to it.
    fn gamedir_operator(&mut self, words: &Words) {
        if words.argv.len() == ALONE {
            let path = self.server.quakeworld.gamedir.path();
            self.print(format!("Current gamedir: {path}\n"));
            return;
        }
        let [_, dir] = words.argv.as_slice() else {
            self.print("Usage: gamedir <newdir>\n");
            return;
        };
        let dir = String::from_utf8_lossy(dir).into_owned();
        if !is_single_filename(&dir) {
            self.print("Gamedir should be a single filename, not a path\n");
            return;
        }
        self.server.quakeworld.gamedir.com_gamedir(&dir);
        self.set_star_gamedir(&dir);
    }

    /// `SV_Gamedir` (QW-15.4): the serverinfo's `*gamedir` printed, or set to a single file
    /// name with the search path left as it is. FTE's console has it in every game (FTEBI-53.3).
    pub(crate) fn sv_gamedir_operator(&mut self, words: &Words) {
        let is_ftes = self.server.builtins.engine().profile.starts_as_fte();
        if words.argv.len() == ALONE {
            let current = self
                .server
                .builtins
                .engine_mut()
                .cvars
                .info_mut()
                .value_for_key(InfoTable::Server, b"*gamedir")
                .text()
                .to_vec();
            self.server.builtins.engine_mut().sync_info_buffers();
            let mut line = if is_ftes {
                b"Current gamedir: ".to_vec()
            } else {
                b"Current *gamedir: ".to_vec()
            };
            line.extend_from_slice(&current);
            line.push(b'\n');
            self.print(line);
            return;
        }
        let [_, dir] = words.argv.as_slice() else {
            self.print("Usage: sv_gamedir <newgamedir>\n");
            return;
        };
        let dir = String::from_utf8_lossy(dir).into_owned();
        if !is_single_filename(&dir) {
            self.print(if is_ftes {
                "sv_gamedir should be a single filename, not a path\n"
            } else {
                "*Gamedir should be a single filename, not a path\n"
            });
            return;
        }
        self.set_star_gamedir(&dir);
    }

    /// `Info_SetValueForStarKey (svs.info, "*gamedir", dir, MAX_SERVERINFO_STRING);`, a refusal
    /// printed.
    fn set_star_gamedir(&mut self, dir: &str) {
        let cvars = &mut self.server.builtins.engine_mut().cvars;
        let high = cvars.high_chars();
        let set = cvars.info_mut().set_value_for_star_key(
            InfoTable::Server,
            b"*gamedir",
            dir.as_bytes(),
            high,
        );
        if let Err(refusal) = set {
            self.print(InfoRefusal::message(refusal));
        }
        self.server.builtins.engine_mut().sync_info_buffers();
    }

    /// `CL_Color_f` on local client `id`'s console (QW-15.9): with no argument its userinfo's
    /// `topcolor` and `bottomcolor`; else each `atoi` masked to 15 and held to 13, and each
    /// set as [`World::set_userinfo_setting`] sets it.
    pub(crate) fn color_quake_world(&mut self, id: ClientId, words: &Words) {
        let colour = |word: &[u8]| (atoi(word) & COLOR_MASK).min(MAX_COLOR);
        let (top, bottom) = match words.argv.as_slice() {
            [] => return,
            [_] => {
                let mut line = b"\"color\" is \"".to_vec();
                for (n, key) in COLOR_KEYS.into_iter().enumerate() {
                    if n > 0 {
                        line.push(b' ');
                    }
                    line.extend_from_slice(&self.userinfo_value(id, key));
                }
                line.extend_from_slice(b"\"\n");
                self.print(line);
                self.print("color <0-13> [0-13]\n");
                return;
            }
            [_, both] => (colour(both), colour(both)),
            [_, top, bottom, ..] => (colour(top), colour(bottom)),
        };
        for (key, value) in COLOR_KEYS.into_iter().zip([top, bottom]) {
            self.set_userinfo_setting(id, key, value.to_string().as_bytes());
        }
    }

    /// `Cvar_Command` of one of the client's [`USERINFO_SETTINGS`] on local client `id`'s
    /// console (QW-15.9): with no argument `"<name>" is "<value>"`, its userinfo's value; else
    /// set to the first argument as [`World::set_userinfo_setting`] sets it.
    pub(crate) fn userinfo_setting_quakeworld(&mut self, id: ClientId, words: &Words) {
        let [name, value, ..] = words.argv.as_slice() else {
            if let Some(name) = words.argv.first() {
                let mut line = b"\"".to_vec();
                line.extend_from_slice(name);
                line.extend_from_slice(b"\" is \"");
                line.extend_from_slice(&self.userinfo_value(id, name));
                line.extend_from_slice(b"\"\n");
                self.print(line);
            }
            return;
        };
        self.set_userinfo_setting(id, name, value);
    }

    /// The value of `key` in local client `id`'s own userinfo, as `Cvar_Command` prints the
    /// setting's string.
    fn userinfo_value(&self, id: ClientId, key: &[u8]) -> Vec<u8> {
        self.local_userinfo(id).value_for_key(key)
    }

    /// Local client `id`'s own userinfo, `cls.userinfo`: what its console set, kept whether
    /// or not it is in use, over the userinfo it connects with by default (QW-8.5, QW-15.9).
    #[must_use]
    pub fn local_userinfo(&self, id: ClientId) -> InfoString {
        self.local_userinfo.get(&id).cloned().unwrap_or_else(|| {
            let words = tokenize(id.connect_line().as_bytes(), ParseRules::QuakeWorld);
            InfoString::of(
                words.argv.get(1).map_or_default(Vec::as_slice),
                MAX_INFO_STRING,
            )
        })
    }

    /// `Cvar_Set` of a userinfo setting on local client `id`'s client: `Info_SetValueForKey
    /// (cls.userinfo, var_name, value, MAX_INFO_STRING);`, then once connected it sends
    /// `setinfo "<key>" "<value>"`, which sets its userinfo on the server. A local client not
    /// in use sends nothing, and connects with its userinfo when it joins.
    fn set_userinfo_setting(&mut self, id: ClientId, key: &[u8], value: &[u8]) {
        let mut info = self.local_userinfo(id);
        match info.set_value_for_key(key, value, HighChars::Client) {
            Ok(()) => drop(self.local_userinfo.insert(id, info)),
            Err(refusal) => self.print(refusal.message()),
        }
        if !self.server.clients.is_active(id) {
            return;
        }
        let Some(slot) = self.server.clients.get_mut(id) else {
            return;
        };
        let mut text = b"setinfo \"".to_vec();
        text.extend_from_slice(key);
        text.extend_from_slice(b"\" \"");
        text.extend_from_slice(value);
        text.extend_from_slice(b"\"\n");
        slot.commands.push(text);
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cl_parse.c, CL_CheckOrDownloadFile, Model_NextDownload, Sound_NextDownload, CL_RequestNextDownload, CL_ParseDownload, CL_ParseServerData
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cl_main.c, CL_Download_f
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/common.c, COM_InitFilesystem, COM_Gamedir, COM_StripExtension, COM_CreatePath

//! QuakeWorld's client downloads and game directory (`docs/spec/quakeworld.md`, QW-24): the
//! sounds, models and skins the server names, each checked on the search path and fetched
//! from the server when it is not there, a chunk a packet, written to a temporary file and
//! renamed once whole; the `download` command's single file; and the game directory the
//! serverdata names, whose configuration is run when it is a new one.

use qs_sim::Files;

use super::{CHECKED_MODELS, QuakeWorld, Stage};
use crate::client::{Client, Event, GameState, ModelIndex, ParseError};
use crate::message::Reader;
use crate::models::Models;

/// "`if (percent != 100)`": the percent of a download's last chunk.
const WHOLE: i32 = 100;
/// "`if (size == -1)`": the size of a chunk the server could not send.
const NOT_FOUND: i32 = -1;
/// The skins' directory, which a skin is written under `qw/` for: "`if
/// (strncmp(cls.downloadtempname,"skins/",6))`".
const SKINS_DIR: &str = "skins/";
/// "`sprintf (name, "qw/%s", cls.downloadtempname);`": where a skin is written.
const SKINS_GAMEDIR: &str = "qw";
/// `COM_InitFilesystem`'s last game directory, `COM_AddGameDirectory (va("%s/qw",
/// com_basedir));`, and `COM_Gamedir`'s two that add no search path.
const BASE_GAMEDIRS: [&str; 2] = ["id1", SKINS_GAMEDIR];
/// "`if (strstr(dir, "..") || strstr(dir, "/") || strstr(dir, "\\") || strstr(dir, ":"))`".
const GAMEDIR_REFUSED: [&str; 4] = ["..", "/", "\\", ":"];
/// What `CL_ParseServerData` runs for a new game directory with a `config.cfg`.
const GAMEDIR_CONFIG: &[u8] = b"cl_warncmd 0\nexec config.cfg\nexec frontend.cfg\ncl_warncmd 1\n";

/// `cls.downloadtype`: what the download under way is for (QW-24.1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum DownloadType {
    /// `dl_none`.
    #[default]
    None,
    /// `dl_single`, the `download` command's.
    Single,
    /// `dl_skin`, `Skin_NextDownload`'s.
    Skin,
    /// `dl_model`, `Model_NextDownload`'s.
    Model,
    /// `dl_sound`, `Sound_NextDownload`'s.
    Sound,
}

/// What `CL_CheckOrDownloadFile` found (QW-24.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fetch {
    /// The file is there, or is not to be fetched: "`return true;`".
    Here,
    /// A download of it started.
    Started,
}

/// `cls`'s download (QW-24.1): its kind, the list entry it is at, the file's name and the
/// temporary name it is written under, the file being written and the percent last sent.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Download {
    /// `cls.downloadtype`.
    pub(super) kind: DownloadType,
    /// `cls.downloadnumber`.
    pub(super) number: usize,
    /// `cls.downloadname`.
    name: String,
    /// `cls.downloadtempname`.
    tempname: String,
    /// `cls.download`: the path of the file being written, `None` for none.
    open: Option<String>,
    /// `cls.downloadpercent`.
    percent: i32,
}

impl Download {
    /// Whether a file is being written, `if (cls.download)`.
    pub(super) const fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// `CL_Disconnect`'s "`if (cls.download) { fclose(cls.download); cls.download = NULL; }`".
    pub(super) fn close(&mut self) {
        self.open = None;
    }
}

/// What `COM_Gamedir` did (QW-24.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GamedirChange {
    /// A name with a path in it: "`Gamedir should be a single filename, not a path`".
    Refused,
    /// "`still the same`".
    Same,
    /// The game directory changed, and every cached skin is flushed with it, `Cache_Flush`.
    Changed,
}

/// The client's game directory and the files it writes (QW-24.6): `com_basedir`,
/// `gamedirfile` and `com_gamedir`, which start as `COM_InitFilesystem` leaves them, the
/// `qw` directory added last.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct GameDir {
    /// The host's files, which the downloads and demos are written to.
    pub(super) files: Files,
    /// `com_basedir`.
    basedir: String,
    /// `gamedirfile`.
    pub(super) file: String,
    /// `com_gamedir`.
    pub(super) path: String,
}

impl Default for GameDir {
    fn default() -> Self {
        Self::under(Files::default(), ".")
    }
}

impl GameDir {
    /// `COM_InitFilesystem` under `basedir`, writing to `files`: "`COM_AddGameDirectory
    /// (va("%s/qw", com_basedir) );`" last, so the game directory is `qw`.
    fn under(files: Files, basedir: &str) -> Self {
        Self {
            files,
            basedir: basedir.to_owned(),
            file: SKINS_GAMEDIR.to_owned(),
            path: format!("{basedir}/{SKINS_GAMEDIR}"),
        }
    }

    /// `COM_Gamedir (dir)` (QW-24.6): a name with a path in it refused, the same name
    /// nothing; else `gamedirfile` is the name, and `com_gamedir` under the base directory
    /// unless it is `id1` or `qw`, which "`return;`" before it is set.
    fn change(&mut self, dir: &str) -> GamedirChange {
        if GAMEDIR_REFUSED.iter().any(|part| dir.contains(part)) {
            return GamedirChange::Refused;
        }
        if self.file == dir {
            return GamedirChange::Same;
        }
        dir.clone_into(&mut self.file);
        if !BASE_GAMEDIRS.contains(&dir) {
            self.path = format!("{}/{dir}", self.basedir);
        }
        GamedirChange::Changed
    }

    /// `COM_CreatePath (path)`: each directory of `path` made, from its second character on.
    fn create_path(&self, path: &str) {
        for (at, c) in path.char_indices().skip(1) {
            if c == '/' {
                self.files
                    .host()
                    .make_dir(path.get(..at).unwrap_or_default());
            }
        }
    }

    /// Where a download's file `name` is written: "`if (strncmp(cls.downloadtempname,
    /// "skins/",6)) sprintf (name, "%s/%s", com_gamedir, ...); else sprintf (name, "qw/%s",
    /// ...);`". id's `qw/` is relative to the working directory, which id runs from the base
    /// directory; the host's working directory is any, so a skin goes under `com_basedir`'s
    /// `qw/`, where the search path finds it (QW-24.4).
    fn written(&self, tempname: &str, name: &str) -> String {
        if tempname.starts_with(SKINS_DIR) {
            format!("{}/{SKINS_GAMEDIR}/{name}", self.basedir)
        } else {
            format!("{}/{name}", self.path)
        }
    }
}

/// `COM_StripExtension`: `name` up to its first `.`.
pub(super) fn strip_extension(name: &[u8]) -> &[u8] {
    let end = name.iter().position(|&c| c == b'.').unwrap_or(name.len());
    name.get(..end).unwrap_or(name)
}

impl QuakeWorld {
    /// The files `other`, a client on the same machine, writes to, under its base directory,
    /// with the game directory `COM_InitFilesystem`'s (QW-24.6).
    pub(in crate::client) fn share_files(&mut self, other: &Self) {
        self.gamedir = GameDir::under(other.gamedir.files.clone(), &other.gamedir.basedir);
    }
}

impl Client {
    /// The files the client writes its downloads to and the base directory they are under,
    /// `com_basedir` (QW-24.6), which the host gives; the game directory is `qw` again, as
    /// `COM_InitFilesystem` leaves it. Nothing for a client of Quake's protocol.
    pub fn set_files(&mut self, files: Files, basedir: &str) {
        if let Some(qw) = match &mut self.state {
            GameState::QuakeWorld(state) => Some(&mut **state),
            GameState::Quake | GameState::Hexen2(_) => None,
        } {
            qw.gamedir = GameDir::under(files, basedir);
        }
    }

    /// The file being downloaded and the percent of it read, for the console's download bar,
    /// `if (cls.download)` (QW-24.5); `None` while none is.
    #[must_use]
    pub fn download_progress(&self) -> Option<(&str, i32)> {
        let qw = match &self.state {
            GameState::QuakeWorld(state) => Some(&**state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }?;
        qw.download
            .is_open()
            .then_some((qw.download.name.as_str(), qw.download.percent))
    }

    /// `CL_ParseServerData`'s game directory (QW-24.6): one not the client's, without case,
    /// writes the configuration, `Host_WriteConfiguration`, before `COM_Gamedir` changes to
    /// it, and its `config.cfg`, when there is one, is run with `frontend.cfg` and the
    /// warnings off, the text added to `stuffed`.
    pub(super) fn serverdata_gamedir(
        &mut self,
        dir: &[u8],
        events: &mut Vec<Event>,
        stuffed: &mut Vec<u8>,
    ) {
        let dir = String::from_utf8_lossy(dir).into_owned();
        let Some(qw) = self.qw_mut() else {
            return;
        };
        let new = !qw.gamedir.file.eq_ignore_ascii_case(&dir);
        if new {
            events.push(Event::WriteConfiguration);
        }
        match qw.gamedir.change(&dir) {
            GamedirChange::Refused => events.push(Event::Print(
                b"Gamedir should be a single filename, not a path\n".to_vec(),
            )),
            GamedirChange::Same => {}
            GamedirChange::Changed => qw.skins.flush(),
        }
        let config = format!("{}/config.cfg", qw.gamedir.path);
        if new && qw.gamedir.files.host().exists(&config) {
            stuffed.extend_from_slice(GAMEDIR_CONFIG);
        }
    }

    /// `CL_CheckOrDownloadFile (filename)` (QW-24.2): a name with `..` refused, a file on the
    /// search path there; else its download asked for, written under the name to its first
    /// `.` and `.tmp`, and the list's next entry counted.
    pub(super) fn check_or_download(
        &mut self,
        filename: &str,
        models: &mut dyn Models,
        events: &mut Vec<Event>,
    ) -> Fetch {
        if filename.contains("..") {
            events.push(Event::Print(
                b"Refusing to download a path with ..\n".to_vec(),
            ));
            return Fetch::Here;
        }
        if models.load(filename).is_some() {
            return Fetch::Here;
        }
        let Some(qw) = self.qw_mut() else {
            return Fetch::Here;
        };
        // QW-26.2: "`ZOID - can't download when recording`", naming the download before.
        if qw.demos.recording() {
            events.push(Event::Print(
                format!("Unable to download {} in record mode.\n", qw.download.name).into_bytes(),
            ));
            return Fetch::Here;
        }
        // QW-26.5: "`ZOID - can't download when playback`".
        if qw.demos.playing() {
            return Fetch::Here;
        }
        filename.clone_into(&mut qw.download.name);
        events.push(Event::Print(
            format!("Downloading {filename}...\n").into_bytes(),
        ));
        let stem = String::from_utf8_lossy(strip_extension(filename.as_bytes())).into_owned();
        qw.download.tempname = format!("{stem}.tmp");
        events.push(Event::ServerCommand(
            format!("download {filename}").into_bytes(),
        ));
        qw.download.number = qw.download.number.saturating_add(1);
        Fetch::Started
    }

    /// `Sound_NextDownload` (QW-24.3): "`Checking sounds...`" at the list's start, each sound
    /// from the one it is at checked under `sound/`, stopping at one that starts a download;
    /// with every one there, the model list asked for.
    pub(super) fn sound_next_download(&mut self, models: &mut dyn Models, events: &mut Vec<Event>) {
        let Some(qw) = self.qw_mut() else {
            return;
        };
        if qw.download.number == 0 {
            events.push(Event::Print(b"Checking sounds...\n".to_vec()));
            qw.download.number = 1;
        }
        qw.download.kind = DownloadType::Sound;
        while let Some(name) = self.list_entry(|qw| &qw.sound_names) {
            if self.check_or_download(&format!("sound/{name}"), models, events) == Fetch::Started {
                return;
            }
            self.next_entry();
        }
        if let Some(qw) = self.qw_mut() {
            events.push(qw.list_command("modellist", 0));
        }
    }

    /// `Model_NextDownload` (QW-24.3): "`Checking models...`" at the list's start, each model
    /// but a brush model's `*n` checked, stopping at one that starts a download; with every
    /// one there, each is loaded and the first signon buffer asked for (QW-14.2), or for a
    /// model that cannot be, its name and the game directory's client pack printed and the
    /// client disconnected.
    pub(super) fn model_next_download(
        &mut self,
        models: &mut dyn Models,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        let qw = self.qw_reading()?;
        if qw.download.number == 0 {
            events.push(Event::Print(b"Checking models...\n".to_vec()));
            qw.download.number = 1;
        }
        qw.download.kind = DownloadType::Model;
        while let Some(name) = self.list_entry(|qw| &qw.model_names) {
            // "inline brush model"
            if !name.starts_with('*')
                && self.check_or_download(&name, models, events) == Fetch::Started
            {
                return Ok(());
            }
            self.next_entry();
        }
        self.load_model_list(models, events)
    }

    /// The models of the whole list loaded (QW-14.2): a server's model that cannot be prints
    /// "`The required model file '%s' could not be found or downloaded.`" and the client pack
    /// to get, and disconnects, `CL_Disconnect`; one of the client's own stops the client,
    /// `Mod_ForName (..., true)`.
    fn load_model_list(
        &mut self,
        models: &mut dyn Models,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        let qw = self.qw_reading()?;
        let listed = qw.model_names.len();
        let mut names: Vec<String> = qw.model_names.clone();
        names.extend(QuakeWorld::client_models().map(str::to_owned));
        let mut infos = vec![None];
        for (i, name) in names.iter().enumerate() {
            let Some(info) = models.describe(name) else {
                if self.misses_model(name, ModelIndex::new(infos.len()), events) {
                    infos.push(None);
                    continue;
                }
                if i >= listed {
                    return Err(ParseError::ModelNotFound(name.clone()));
                }
                events.push(Event::Print(
                    format!(
                        "\nThe required model file '{name}' could not be found or downloaded.\n\n"
                    )
                    .into_bytes(),
                ));
                events.push(Event::Print(
                    format!(
                        "You may need to download or purchase a {} client pack in order to play \
                         on this server.\n\n",
                        self.qw_reading()?.gamedir.file
                    )
                    .into_bytes(),
                ));
                self.disconnect_quake_world(events);
                if let Some(qw) = self.qw_mut() {
                    qw.missing_model = Some(name.clone());
                }
                return Ok(());
            };
            // `Mod_LoadAliasModel`, connected: `sprintf(st, "setinfo %s %d", ..., (int)crc);`.
            if let Some((_, key)) = CHECKED_MODELS.iter().find(|(model, _)| model == name) {
                events.push(Event::ServerCommand(
                    format!("setinfo {key} {}", info.crc).into_bytes(),
                ));
            }
            infos.push(Some(info));
        }
        self.finish_model_list(names, infos, events)?;
        self.load_effect_models(models);
        self.demo_level();
        Ok(())
    }

    /// The list entry `cls.downloadnumber` is at, counted from 1, `None` past the list's end.
    fn list_entry(&mut self, list: impl Fn(&QuakeWorld) -> &Vec<String>) -> Option<String> {
        let qw = self.qw_mut()?;
        let at = qw.download.number.checked_sub(1)?;
        list(qw).get(at).cloned()
    }

    /// `cls.downloadnumber++`.
    fn next_entry(&mut self) {
        let Some(qw) = self.qw_mut() else {
            return;
        };
        qw.download.number = qw.download.number.saturating_add(1);
    }

    /// `CL_RequestNextDownload` (QW-24.4): the next file of the list being checked, nothing
    /// for the `download` command's; with none, "`Unknown download type.`" under `developer`.
    pub(super) fn request_next_download(
        &mut self,
        models: &mut dyn Models,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        match self.qw_reading()?.download.kind {
            DownloadType::Single => {}
            DownloadType::Skin => self.skin_next_download(models, events),
            DownloadType::Model => self.model_next_download(models, events)?,
            DownloadType::Sound => self.sound_next_download(models, events),
            DownloadType::None => {
                if self.settings.screen.developer != 0.0 {
                    events.push(Event::Print(b"Unknown download type.\n".to_vec()));
                }
            }
        }
        Ok(())
    }

    /// `CL_ParseDownload` (QW-24.4): a chunk's size and percent, then its bytes. A size of -1
    /// is "`File not found.`" and the next file; a chunk with no file open opens one at the
    /// temporary name, its directories made, or, when it cannot be, skips its bytes, prints
    /// "`Failed to open %s`" and goes on to the next file. The bytes are written; a chunk
    /// short of the whole asks for the next, `nextdl`, and the last closes the file, renames
    /// it to its own name and goes on to the next file.
    pub(super) fn parse_download(
        &mut self,
        r: &mut Reader<'_>,
        models: &mut dyn Models,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        let size = r.short();
        let percent = r.byte();
        // QW-26.5: "`not in demo playback`".
        if self.quakeworld_demo_playing() {
            if let Ok(size) = usize::try_from(size) {
                r.bytes(size);
            }
            return Ok(());
        }
        if size == NOT_FOUND {
            events.push(Event::Print(b"File not found.\n".to_vec()));
            let download = &mut self.qw_reading()?.download;
            if download.is_open() {
                events.push(Event::Print(
                    b"cls.download shouldn't have been set\n".to_vec(),
                ));
                download.close();
            }
            return self.request_next_download(models, events);
        }
        // QW-24.4: a size below -1 moves `msg_readcount` back and writes from before the
        // buffer, which no server sends; the message is refused.
        let size = usize::try_from(size).map_err(|_| ParseError::BadMessage)?;
        let qw = self.qw_reading()?;
        if !qw.download.is_open() {
            let path = qw
                .gamedir
                .written(&qw.download.tempname, &qw.download.tempname);
            qw.gamedir.create_path(&path);
            if qw.gamedir.files.host().create(&path).is_err() {
                let _skipped = r.bytes(size);
                events.push(Event::Print(
                    format!("Failed to open {}\n", qw.download.tempname).into_bytes(),
                ));
                return self.request_next_download(models, events);
            }
            qw.download.open = Some(path);
        }
        let chunk = r.bytes(size);
        if let Some(path) = &qw.download.open {
            qw.gamedir.files.host().append(path, chunk);
        }
        if percent != WHOLE {
            qw.download.percent = percent;
            events.push(Event::ServerCommand(b"nextdl".to_vec()));
            return Ok(());
        }
        let download = &qw.download;
        if download.tempname != download.name {
            let old = qw.gamedir.written(&download.tempname, &download.tempname);
            let new = qw.gamedir.written(&download.tempname, &download.name);
            if qw.gamedir.files.host().rename(&old, &new).is_err() {
                events.push(Event::Print(b"failed to rename.\n".to_vec()));
            }
        }
        qw.download.open = None;
        qw.download.percent = 0;
        self.request_next_download(models, events)
    }

    /// `download <datafile>`, `CL_Download_f` (QW-24.5): "`Must be connected.`" while
    /// disconnected, its usage without one word; else the file under the game directory, its
    /// directories made, is opened under its own name and asked for, `download %s\n`. What it
    /// printed. Nothing for a client of Quake's protocol.
    pub fn download_file(&mut self, words: &[Vec<u8>]) -> Vec<Event> {
        let Some(qw) = (match &mut self.state {
            GameState::QuakeWorld(state) => Some(&mut **state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }) else {
            return Vec::new();
        };
        if qw.connection.stage == Stage::Disconnected {
            return vec![Event::Print(b"Must be connected.\n".to_vec())];
        }
        let [_, file] = words else {
            return vec![Event::Print(b"Usage: download <datafile>\n".to_vec())];
        };
        let file = String::from_utf8_lossy(file).into_owned();
        let name = format!("{}/{file}", qw.gamedir.path);
        for (at, c) in name.char_indices() {
            if c == '/' {
                qw.gamedir
                    .files
                    .host()
                    .make_dir(name.get(..at).unwrap_or_default());
            }
        }
        name.clone_into(&mut qw.download.tempname);
        qw.download.open = qw
            .gamedir
            .files
            .host()
            .create(&name)
            .ok()
            .map(|()| name.clone());
        qw.download.name = name;
        qw.download.kind = DownloadType::Single;
        qw.forward(format!("download {file}\n").as_bytes());
        Vec::new()
    }
}

#[cfg(test)]
pub(super) mod tests;

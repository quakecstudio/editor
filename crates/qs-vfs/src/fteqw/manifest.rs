// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/fs.c, FS_Manifest_ParseTokens, FS_Manifest_SetDefaultSettings, FS_Manifest_ReadMem, FS_GamedirIsOkay
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, COM_StringParse
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/cmd.c, Cmd_TokenizeString

//! FTE's manifests (FS-7.4): the file `default.fmf` that says which game a base directory has,
//! which folders it is in, and the settings it starts with.

use super::games::Game;

/// The most folders a manifest may name.
const MAX_FOLDERS: usize = 8;

/// The file that FTE saves its settings in when nothing says another.
const USUAL_CONFIG: &str = "fte.cfg";

/// What the name of a file of settings ends in.
const CONFIG_EXTENSION: &str = ".cfg";

/// The game of a manifest that does not name one.
const USUAL_GAME: &str = "quake";

/// The version of manifests from which FTE passes over a line it does not know.
const FORGIVING_VERSION: i32 = 2;

/// The beginnings of the names that a game folder may not have.
const REFUSED_FOLDERS: [&str; 5] = ["downloads", "docs", "help", "bin", "lib"];

/// Lines about packages to download, about the engine's updates and about the window, which change
/// nothing here.
const PASSED_OVER: [&str; 17] = [
    "minver",
    "maxver",
    "eula",
    "downloadsurl",
    "install",
    "schemes",
    "rtcbroker",
    "updateurl",
    "icon",
    "disablehomedir",
    "homedirmode",
    "filedependancies",
    "archiveddependancies",
    "archivedpackage",
    "library",
    "package",
    "basedir",
];

/// The commands that a manifest runs after the game's `default.cfg`.
const AFTER_DEFAULTS: [&str; 4] = ["bind", "set", "seta", "alias"];

/// What a folder is to the game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    /// One of the game's own folders.
    Base,
    /// A mod's.
    Mod,
}

/// Where the files of a folder are taken from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Holds {
    /// The folder and its packs.
    Files,
    /// The folder, its packs, and `quakespasm.pak` of the base directory.
    FilesAndQuakeSpasm,
    /// The packs of the base directory itself.
    BasePacks,
}

/// Whether other computers are told a folder's name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Told {
    Everyone,
    Nobody,
}

/// A folder that a manifest names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Folder {
    pub(super) name: String,
    pub(super) part: Part,
    pub(super) holds: Holds,
    pub(super) told: Told,
}

/// A manifest.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Manifest {
    pub(super) game: Option<String>,
    pub(super) title: Option<String>,
    pub(super) protocol: Option<String>,
    pub(super) config: String,
    pub(super) commands: Option<String>,
    pub(super) after_defaults: String,
    pub(super) folders: Vec<Folder>,
    version: i32,
    /// What it has to say to the person who wrote it.
    pub(super) messages: Vec<String>,
}

/// Whether FTE knew a line of a manifest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Line {
    Known,
    Unknown,
}

impl Manifest {
    /// The manifest of a game that has none: what FTE knows of `game`.
    pub(super) fn of_game(game: &Game) -> Self {
        let mut manifest = Self {
            game: Some(game.name.to_owned()),
            config: game.config.to_owned(),
            ..Self::default()
        };
        manifest.fill_in(game);
        manifest
    }

    /// The manifest `text`, or `None` when it is empty or has a line that its version of
    /// manifests does not know. `stem` is the name of its file without `.fmf`.
    pub(super) fn read(text: &str, stem: &str) -> Option<Self> {
        if text.trim_start_matches([' ', '\t', '\r', '\n']).is_empty() {
            return None;
        }
        let title =
            (!stem.is_empty() && !stem.eq_ignore_ascii_case("default")).then(|| stem.to_owned());
        let mut manifest = Self {
            title,
            config: USUAL_CONFIG.to_owned(),
            ..Self::default()
        };
        let mut rest = text;
        while !rest.is_empty() {
            let line;
            (line, rest) = Words::next_line(rest);
            if manifest.take(&line) == Line::Unknown && manifest.version < FORGIVING_VERSION {
                return None;
            }
        }
        let game = manifest.game.get_or_insert_with(|| USUAL_GAME.to_owned());
        match Game::named(game) {
            Some(game) => manifest.fill_in(game),
            None => {
                let title = game.clone();
                manifest.title.get_or_insert(title);
            }
        }
        Some(manifest)
    }

    /// Gives it what it leaves out of what FTE knows of `game`.
    fn fill_in(&mut self, game: &Game) {
        if !self.folders.iter().any(|folder| folder.part == Part::Base) {
            for folder in game.folders {
                self.add_folder(folder, Part::Base);
            }
        }
        self.protocol
            .get_or_insert_with(|| game.protocol.to_owned());
        self.commands.get_or_insert_with(|| game.text());
        self.title.get_or_insert_with(|| game.title.to_owned());
    }

    /// Takes in one line.
    fn take(&mut self, line: &Words<'_>) -> Line {
        let Some(command) = line.words.first() else {
            return Line::Known;
        };
        let command = command.strip_prefix('*').unwrap_or(command);
        let value = || line.words.get(1).cloned().unwrap_or_default();
        let lower = command.to_ascii_lowercase();
        match lower.as_str() {
            "ftemanifestver" | "ftemanifest" => self.version = number(&value()),
            "game" => self.game = Some(value()),
            "name" => self.title = Some(value()),
            "protocolname" => self.protocol = Some(value()),
            "mainconfig" => {
                let name = value();
                let whole = name.ends_with(CONFIG_EXTENSION);
                self.config = name;
                if !whole {
                    self.config.push_str(CONFIG_EXTENSION);
                }
            }
            "defaultexec" => self.commands = Some(value()),
            "basegame" => self.add_folder(&value(), Part::Base),
            "gamedir" => self.add_folder(&value(), Part::Mod),
            name if name.starts_with('-') => {
                let command = command.strip_prefix('-').unwrap_or_default();
                let commands = self.commands.get_or_insert_default();
                commands.extend([command, " ", line.after_first, "\n"]);
            }
            name if name.starts_with('+') || AFTER_DEFAULTS.contains(&name) => {
                let line = format!("{command} {}\n", line.after_first);
                self.after_defaults.push_str(&line);
            }
            name if PASSED_OVER.contains(&name) => {}
            _ => {
                self.messages.push(format!("Unknown token: {command}"));
                return Line::Unknown;
            }
        }
        Line::Known
    }

    /// Adds a folder, as a manifest writes it.
    pub(super) fn add_folder(&mut self, written: &str, part: Part) {
        let mut place = self.folders.len();
        let mut folders = self.folders.iter();
        if let Some(at) = folders.position(|had| had.name.eq_ignore_ascii_case(written)) {
            if part == Part::Mod
                || self
                    .folders
                    .get(at)
                    .is_none_or(|had| had.part == Part::Base)
            {
                return;
            }
            // The folder is the game's own, not the mod's.
            self.folders.remove(at);
            place = at;
        }
        if self.folders.len() >= MAX_FOLDERS {
            let message = "Too many game paths specified in manifest";
            self.messages.push(message.to_owned());
            return;
        }
        let (name, mut holds) = match written.strip_prefix('/') {
            Some(name) => (name, Holds::FilesAndQuakeSpasm),
            None => (written, Holds::Files),
        };
        let (name, told) = match name.strip_prefix('*') {
            Some(name) => (name, Told::Nobody),
            None => (name, Told::Everyone),
        };
        if name.is_empty() && told == Told::Nobody {
            holds = Holds::BasePacks;
        } else if !self.is_usable(name) {
            return;
        }
        let folder = Folder {
            name: name.to_owned(),
            part,
            holds,
            told,
        };
        self.folders.insert(place, folder);
    }

    /// Whether a game may be in a folder called `name`. It says why not.
    fn is_usable(&mut self, name: &str) -> bool {
        let message = if name.is_empty()
            || name == "."
            || name.contains(['\n', '\r', ':', '/', '\\', '$'])
            || name == ".."
        {
            format!("Illegal path specified: {name}")
        } else if name.starts_with('.') || name.contains("..") || name.contains('"') {
            format!("Gamedir should be a single filename, not \"{name}\"")
        } else if REFUSED_FOLDERS
            .iter()
            .any(|refused| starts_with_in_any_case(name, refused))
            || super::clean_path(name.as_bytes()).is_none()
        {
            format!("Gamedir should not be \"{name}\"")
        } else {
            return true;
        };
        self.messages.push(message);
        false
    }
}

/// Whether `name` starts with `start`, in any case.
fn starts_with_in_any_case(name: &str, start: &str) -> bool {
    let beginning = name.get(..start.len());
    beginning.is_some_and(|beginning| beginning.eq_ignore_ascii_case(start))
}

/// The number `text` starts with, as C's `atoi` reads it.
fn number(text: &str) -> i32 {
    let text = text.trim_start();
    let end = text.find(|c: char| !c.is_ascii_digit());
    let digits = text.get(..end.unwrap_or(text.len()));
    digits.and_then(|digits| digits.parse().ok()).unwrap_or(0)
}

/// The words of a line, and the text after the first.
struct Words<'a> {
    words: Vec<String>,
    after_first: &'a str,
}

impl<'a> Words<'a> {
    /// The first line of `text`, and the text after it.
    fn next_line(text: &'a str) -> (Self, &'a str) {
        let mut words = Vec::new();
        let mut rest = text;
        let mut after_first = None;
        loop {
            rest = rest.trim_start_matches(|c: char| c <= ' ' && c != '\n');
            if words.len() == 1 && after_first.is_none() && !rest.starts_with('\n') {
                after_first = Some(rest);
            }
            if let Some(next) = rest.strip_prefix('\n') {
                rest = next;
                break;
            }
            if rest.is_empty() {
                break;
            }
            if rest.starts_with("//") {
                rest = rest
                    .get(rest.find('\n').unwrap_or(rest.len())..)
                    .unwrap_or_default();
                continue;
            }
            if let Some(comment) = rest.strip_prefix("/*") {
                rest = comment.split_once("*/").map_or("", |(_, after)| after);
                continue;
            }
            let word;
            (word, rest) = next_word(rest);
            words.push(word);
        }
        let after = after_first.unwrap_or_default();
        let after = after
            .get(..after.len().saturating_sub(rest.len()))
            .unwrap_or_default()
            .trim_end_matches(['\n', '\r']);
        let line = Self {
            words,
            after_first: after,
        };
        (line, rest)
    }
}

/// The word `text` starts with, and the text after it. A word in quotes may hold spaces, and two
/// quotes in it are one.
fn next_word(text: &str) -> (String, &str) {
    let Some(quoted) = text.strip_prefix('"') else {
        let end = text.find(|c: char| c <= ' ').unwrap_or(text.len());
        let (word, rest) = text.split_at_checked(end).unwrap_or((text, ""));
        return (word.to_owned(), rest);
    };
    let mut word = String::new();
    let mut rest = quoted;
    while let Some((before, after)) = rest.split_once('"') {
        word.push_str(before);
        rest = after;
        let Some(more) = rest.strip_prefix('"') else {
            return (word, rest);
        };
        word.push('"');
        rest = more;
    }
    word.push_str(rest);
    (word, "")
}

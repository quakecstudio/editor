// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_main.c, CL_ExecInitialConfigs
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, COM_ParsePlusSets
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, Q_InitProgs
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_main.c, SV_StartInitialMap

//! [`Start`]: how FTE's engine starts a game that it found in the base directory (FTEBI-53): the
//! commands it runs, the program it chooses and the map it opens on.

use core::cmp::Ordering;

use qc_builtins::engine_state::Starting;
use qc_builtins::fte::parse::{Escapes, Quotes, Words, quoted};
use qs_bytes::atof::strtod;
use qs_vfs::{BaseFolders, FteqwGame, LoadedFile, StdFs, Vfs};

use crate::spawn::c_atoi;
use crate::{FteqwStart, HostState};

/// The programs a server may have, id's for `NetQuake` and `QuakeWorld`'s.
const PROGS: &str = "progs.dat";
const QW_PROGS: &str = "qwprogs.dat";

/// The file that gives some maps programs of their own.
const MAP_LIST: &str = "maplist.txt";

/// A name for `pr_ssqc_progs` that is this long is passed over.
const LONGEST_PROGRAM: usize = 64;

/// The room `COM_ParsePlusSets` has for a word in quotes.
const WORD_ROOM: usize = 8192;

/// The files that start a game, by which FTE knows whose it is.
const QUAKE_START: &str = "quake.rc";
const HEXEN2_START: &str = "hexen.rc";
const DEFAULTS: &str = "default.cfg";

/// The maps a game may open on, in the order FTE tries them: Quake's, Hexen II's and Half-Life's.
const FIRST_MAPS: [&str; 3] = ["start", "demo1", "c0a0"];

/// What starts a game: its search path, and the words after the program's name.
pub struct Start<'a> {
    files: &'a Vfs<StdFs>,
    words: &'a [String],
}

impl<'a> Start<'a> {
    pub const fn new(files: &'a Vfs<StdFs>, words: &'a [String]) -> Self {
        Self { files, words }
    }

    fn game(&self) -> Option<&FteqwGame> {
        self.files.fteqw_game()
    }

    /// How deep the file `name` is; one that is missing is the deepest.
    fn depth(&self, name: &str, base: BaseFolders) -> usize {
        let depth = self.files.depth(name.as_bytes(), base);
        depth.unwrap_or(usize::MAX)
    }

    /// `COM_ParsePlusSets`: the settings that the command line gives, each a command and its words.
    fn plus_sets(&self) -> Vec<(&str, Vec<&str>)> {
        let is_option = |word: &String| word.starts_with(['+', '-']);
        let starts = self
            .words
            .iter()
            .enumerate()
            .filter(|(_, word)| is_option(word));
        let commands = starts.filter_map(|(at, word)| {
            let after = self.words.get(at.saturating_add(1)..)?;
            // FTE's loop stops before the last word but one.
            if after.len() < 2 {
                return None;
            }
            let after = after.iter().take_while(|word| !is_option(word));
            let after: Vec<&str> = after.map(String::as_str).collect();
            let command = word.get(1..)?;
            let is_whole = match command {
                "set" | "seta" => after.len() == 2,
                "exec" => word.starts_with('-') && after.len() == 1,
                _ => false,
            };
            is_whole.then_some((command, after))
        });
        commands.collect()
    }

    fn plus_text(&self) -> String {
        let mut text = String::new();
        for (command, words) in self.plus_sets() {
            text.push_str(command);
            for word in words {
                let word = quoted(word.as_bytes(), WORD_ROOM, Quotes::Written, Escapes::None);
                text.push(' ');
                text.push_str(&String::from_utf8_lossy(&word));
            }
            text.push('\n');
        }
        text
    }

    /// The commands of a host with no window: only what FTE knows of the game (FTEBI-53.1).
    pub fn bare_text(&self) -> String {
        let commands = self.game().map_or("", FteqwGame::commands);
        format!(
            "cl_warncmd 0\n{commands}\ncl_warncmd 1\n{}",
            self.plus_text()
        )
    }

    /// The commands that a new host runs (FTEBI-53.1).
    pub fn text(&self) -> String {
        let commands = self.game().map_or("", FteqwGame::commands);
        let folder = self.game().map_or("", FteqwGame::public_folder);
        let sets = self.plus_text();
        let defaults = self.depth(DEFAULTS, BaseFolders::Counted);
        let quake = self.depth(QUAKE_START, BaseFolders::Counted);
        let hexen2 = self.depth(HEXEN2_START, BaseFolders::Counted);
        let files = if quake <= defaults && quake <= hexen2 && quake != usize::MAX {
            "exec quake.rc\n"
        } else if hexen2 <= defaults && hexen2 != usize::MAX {
            "exec hexen.rc\n"
        } else if defaults == usize::MAX {
            "exec default.cfg\nexec config.cfg\n"
        } else {
            "exec default.cfg\nexec config.cfg\nexec autoexec.cfg\n"
        };
        let frontend = match self.files.find(b"frontend.cfg") {
            Some(_) => "exec frontend.cfg\n",
            None => "",
        };
        format!(
            "unbindall\nalias restart_ents \"changelevel . .\"\nalias startmap_sp \"map start\"\n\
             alias +attack2 +button3\nalias -attack2 -button3\ncl_warncmd 0\n\
             sv_gamedir \"{folder}\"\n{commands}\n{sets}{files}{frontend}cl_warncmd 1\n{sets}"
        )
    }

    /// What a level's world is made with: `program` is the file of its program, and `host` the last
    /// level's, or none for a new game.
    pub fn options(&self, program: &str) -> FteqwStart {
        FteqwStart {
            program: Some(program.to_owned()),
            starting: Starting::ByTheHost,
            after_defaults: self
                .game()
                .map_or("", FteqwGame::after_defaults)
                .as_bytes()
                .to_vec(),
        }
    }

    /// The settings that say where the game is (FTEBI-53.3).
    pub fn settings(&self) -> Vec<(String, String)> {
        let game_dir = self.files.game_dir();
        let (base, folder) = game_dir.rsplit_once('/').unwrap_or(("", game_dir));
        let title = self.game().map_or("", FteqwGame::title);
        let protocol = self.game().map_or("", FteqwGame::protocol);
        [
            ("fs_gamename", title.to_owned()),
            ("com_protocolname", protocol.to_owned()),
            ("fs_game", folder.to_owned()),
            ("fs_gamepath", format!("{base}/{folder}")),
            ("fs_basepath", format!("{base}/")),
            ("fs_homepath", format!("{base}/")),
        ]
        .map(|(name, value)| (name.to_owned(), value))
        .to_vec()
    }

    /// What the setting `name` is as the level loads: the last level's `host` knows it, and for a
    /// new game the commands above do.
    fn setting(&self, name: &str, host: Option<&HostState>) -> Option<String> {
        if let Some(host) = host {
            return host.setting(name).map(str::to_owned);
        }
        let sets = self.plus_sets().into_iter();
        let given = sets.rev().find_map(|(_, words)| match words.as_slice() {
            [set, value] if *set == name => Some((*value).to_owned()),
            _ => None,
        });
        given.or_else(|| {
            let mut lines = self.game()?.commands().lines().rev();
            lines.find_map(|line| {
                let mut words = line.split_whitespace();
                let is_set = matches!(words.next(), Some("set" | "seta"));
                (is_set && words.next() == Some(name)).then(|| {
                    words
                        .next()
                        .unwrap_or_default()
                        .trim_matches('"')
                        .to_owned()
                })
            })
        })
    }

    /// `Q_InitProgs`: the file of the program that `map` runs, or the first of two that would do
    /// (FTEBI-53.6). `deathmatch` is what a new game sets.
    pub fn program(&self, map: &str, host: Option<&HostState>, deathmatch: Option<&str>) -> String {
        let quake = self.depth(PROGS, BaseFolders::Level);
        let quake_world = self.depth(QW_PROGS, BaseFolders::Level);
        let is_deathmatch = || {
            let asked = self.setting("deathmatch", host);
            let value = deathmatch.map(str::to_owned).or(asked).unwrap_or_default();
            let is_mod = self.words.iter().any(|word| word == "-game");
            !is_mod && strtod(value.as_bytes()).0 != 0.0
        };
        let mut name = match quake.cmp(&quake_world) {
            Ordering::Less => PROGS,
            Ordering::Greater => QW_PROGS,
            Ordering::Equal if is_deathmatch() => QW_PROGS,
            Ordering::Equal => PROGS,
        }
        .to_owned();

        let list = self.depth(MAP_LIST, BaseFolders::Counted);
        if list != usize::MAX && list <= self.depth(&name, BaseFolders::Counted) {
            let text = self.files.load(MAP_LIST.as_bytes()).ok().flatten();
            let text = text.map_or_default(LoadedFile::into_bytes);
            if let Some(listed) = listed_program(&text, map) {
                name = String::from_utf8_lossy(&listed).into_owned();
            }
        }
        if let Some(asked) = self.setting("pr_ssqc_progs", host)
            && !asked.is_empty()
            && asked.len() < LONGEST_PROGRAM
            && !asked.starts_with('*')
        {
            name = asked;
            // `COM_DefaultExtension`.
            let file = name.rsplit('/').next().unwrap_or_default();
            if !file.contains('.') {
                name.push_str(".dat");
            }
        }
        [name.as_str(), QW_PROGS, PROGS]
            .into_iter()
            .find(|name| self.files.find(name.as_bytes()).is_some())
            .map_or_else(|| name.clone(), str::to_owned)
    }

    /// `SV_StartInitialMap`: the map that a game with none named opens on (FTEBI-53.7).
    pub fn first_map(&self) -> Option<String> {
        let game = self.game()?;
        let mut lines = game.commands().lines().rev();
        let alias = lines.find_map(|line| {
            let command = line.strip_prefix("alias startmap_sp ")?;
            let map = command.trim_matches('"').strip_prefix("map ")?;
            Some(map.trim().to_owned())
        });
        let mut maps = alias.into_iter().chain(FIRST_MAPS.map(str::to_owned));
        maps.find(|map| {
            self.files
                .find(format!("maps/{map}.bsp").as_bytes())
                .is_some()
        })
    }
}

/// The program that `maplist.txt` gives the map `map`: the file has the number of its entries, then
/// a map and its program on each line.
fn listed_program(list: &[u8], map: &str) -> Option<Vec<u8>> {
    // The end of a line is no word here.
    let next = |mut at: usize| {
        loop {
            let (word, after) = Words::Console.next(list, at, Escapes::None)?;
            if word != b"\n" {
                return Some((word, after));
            }
            at = after;
        }
    };
    let (count, mut at) = next(0)?;
    for _ in 0..c_atoi(&count) {
        let (listed, after) = next(at)?;
        if listed.eq_ignore_ascii_case(map.as_bytes()) {
            return next(after).map(|(program, _)| program);
        }
        let rest = list.get(after..)?;
        at = after.checked_add(rest.iter().position(|&byte| byte == b'\n')?)?;
    }
    None
}

#[cfg(test)]
mod tests;

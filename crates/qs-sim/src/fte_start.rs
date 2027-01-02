// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_main.c, CL_ExecInitialConfigs
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, COM_ParsePlusSets
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_main.c, SV_StartInitialMap

//! [`FteStart`]: how FTE's engine starts the game that it found in the base directory (FTEBI-53): the
//! commands it runs, the settings that say which game it is, and the map it opens on.

use core::fmt::Write as _;

use qs_vfs::{BaseFolders, FteqwGame, HostFs, Vfs};

use crate::world::HostState;
use crate::{ParseRules, tokenize};

/// The setting that names the server's program, and its second name.
const PROGRAM_SETTING: &str = "sv_progs";
const PROGRAM_SETTINGS: [&str; 2] = [PROGRAM_SETTING, "progs"];

/// The files that start a game, by which FTE knows whose it is.
const QUAKE_START: &str = "quake.rc";
const HEXEN2_START: &str = "hexen.rc";
const DEFAULTS: &str = "default.cfg";

/// The alias of a new game, which a manifest may give another map.
const START_ALIAS: &str = "startmap_sp";

/// The maps a game may open on, in the order FTE tries them: Quake's, Hexen II's and Half-Life's.
const FIRST_MAPS: [&str; 3] = ["start", "demo1", "c0a0"];

/// What starts a game under FTE's engine: its search path, and the words of the command line.
pub struct FteStart<'a, H> {
    files: &'a Vfs<H>,
    words: &'a [String],
}

impl<'a, H: HostFs> FteStart<'a, H> {
    #[must_use]
    pub const fn new(files: &'a Vfs<H>, words: &'a [String]) -> Self {
        Self { files, words }
    }

    /// The console commands of the game's manifest.
    fn commands(&self) -> &str {
        self.files.fteqw_game().map_or_default(FteqwGame::commands)
    }

    /// The command that gives the folder of the game that other computers are told (FS-7.6).
    fn told_folder(&self) -> String {
        let game = self.files.fteqw_game();
        let folder = game.map_or_default(FteqwGame::public_folder);
        format!("sv_gamedir \"{folder}\"")
    }

    /// `COM_ParsePlusSets`: the settings and the files that the command line gives, each a console
    /// command and its words.
    fn plus_sets(&self) -> Vec<(&str, &[String])> {
        let is_option = |word: &String| word.starts_with(['+', '-']);
        let commands = self.words.iter().enumerate().filter_map(|(at, word)| {
            let command = word.strip_prefix(['+', '-'])?;
            let after = self.words.get(at.saturating_add(1)..)?;
            // FTE's loop stops before the last word but one.
            if after.len() < 2 {
                return None;
            }
            let end = after.iter().position(is_option).unwrap_or(after.len());
            let after = after.get(..end)?;
            let is_whole = match command {
                "set" | "seta" => after.len() == 2,
                "exec" => word.starts_with('-') && after.len() == 1,
                _ => false,
            };
            is_whole.then_some((command, after))
        });
        commands.collect()
    }

    /// [`FteStart::plus_sets`] as the console reads them, a line each.
    fn plus_text(&self) -> String {
        let mut text = String::new();
        for (command, words) in self.plus_sets() {
            text.push_str(command);
            for word in words {
                let _infallible = write!(text, " \"{word}\"");
            }
            text.push('\n');
        }
        text
    }

    /// The commands that a new host runs before its first level when it starts on a map with no
    /// script: its folder's name, the manifest's and the command line's (FTEBI-53.1).
    #[must_use]
    pub fn bare(&self) -> String {
        let (commands, sets) = (self.commands(), self.plus_text());
        let folder = self.told_folder();
        format!("cl_warncmd 0\n{folder}\n{commands}\ncl_warncmd 1\n{sets}")
    }

    /// `CL_ExecInitialConfigs`: the commands that a new host runs before its first level, with the
    /// game's own files (FTEBI-53.1).
    #[must_use]
    pub fn script(&self) -> String {
        // A file that is missing is the deepest.
        let depth = |name: &str| {
            let depth = self.files.depth(name.as_bytes(), BaseFolders::Counted);
            depth.unwrap_or(usize::MAX)
        };
        let (commands, sets) = (self.commands(), self.plus_text());
        let (defaults, quake, hexen2) = (depth(DEFAULTS), depth(QUAKE_START), depth(HEXEN2_START));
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
        let folder = self.told_folder();
        format!(
            "unbindall\nalias restart_ents \"changelevel . .\"\nalias {START_ALIAS} \"map start\"\n\
             alias +attack2 +button3\nalias -attack2 -button3\ncl_warncmd 0\n{folder}\n\
             {commands}\n{sets}{files}{frontend}cl_warncmd 1\n{sets}"
        )
    }

    /// The settings that say what the game is and where (FTEBI-53.3).
    #[must_use]
    pub fn settings(&self) -> Vec<(String, String)> {
        let game_dir = self.files.game_dir();
        let (base, folder) = game_dir.rsplit_once('/').unwrap_or(("", game_dir));
        let game = self.files.fteqw_game();
        let title = game.map_or_default(FteqwGame::title);
        let protocol = game.map_or_default(FteqwGame::protocol);
        let base = format!("{base}/");
        [
            ("com_fullgamename", title),
            ("com_protocolname", protocol),
            ("fs_game", folder),
            ("fs_gamepath", game_dir),
            ("fs_basepath", base.as_str()),
            ("fs_homepath", base.as_str()),
        ]
        .map(|(name, text)| (name.to_owned(), text.to_owned()))
        .to_vec()
    }

    /// The program that the setting `sv_progs` names as the level loads (FTEBI-53.6): the last
    /// level's `host` knows it, and for a new one the command line and the manifest do.
    #[must_use]
    pub fn named_program(&self, host: Option<&HostState>) -> Option<String> {
        if let Some(host) = host {
            let named = host.setting(PROGRAM_SETTING);
            return named.filter(|text| !text.is_empty()).map(str::to_owned);
        }
        let sets = self.plus_sets();
        let given = sets.iter().rev().find_map(|(_, words)| match words {
            [name, text] if PROGRAM_SETTINGS.contains(&name.as_str()) => Some(text.clone()),
            _ => None,
        });
        given.or_else(|| {
            self.last_line(|words| match words {
                [set, name, text]
                    if set.starts_with("set") && PROGRAM_SETTINGS.contains(&name.as_str()) =>
                {
                    Some(text.clone())
                }
                _ => None,
            })
        })
    }

    /// What `read` makes of the last of the manifest's commands that it knows.
    fn last_line(&self, read: impl Fn(&[String]) -> Option<String>) -> Option<String> {
        self.commands().lines().rev().find_map(|line| {
            let words = tokenize(line.as_bytes(), ParseRules::Quake).argv;
            let words: Vec<String> = words
                .iter()
                .map(|word| String::from_utf8_lossy(word).into_owned())
                .collect();
            read(&words)
        })
    }

    /// `SV_StartInitialMap`: the map that a game with none named opens on (FTEBI-53.7), `None` when
    /// it has none of them.
    #[must_use]
    pub fn first_map(&self) -> Option<String> {
        let alias = self.last_line(|words| match words {
            [alias, name, command] if alias == "alias" && name == START_ALIAS => {
                command.strip_prefix("map ").map(str::to_owned)
            }
            _ => None,
        });
        let mut maps = alias.into_iter().chain(FIRST_MAPS.map(str::to_owned));
        maps.find(|map| {
            let file = format!("maps/{map}.bsp");
            self.files.find(file.as_bytes()).is_some()
        })
    }
}

#[cfg(test)]
mod tests;

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PR_ResetBuiltins, PR_EnableEBFSBuiltin, PR_SSQC_MapNamedBuiltin

//! Which of FTEQW's functions answers each builtin number of a program (FTEBI-1).
//!
//! A program calls a builtin by its number. FTEQW gives a builtin the number that the program's game
//! has for it, or an extension number, or one of its own for a builtin that the program declares by
//! name alone. [`Numbers`] is the table that results.

pub(crate) mod buffers;
pub(crate) mod digest;
pub(crate) mod encoding;
mod error;
pub(crate) mod extensions;
pub(crate) mod files;
mod free;
pub(crate) mod funstring;
pub(crate) mod guarded;
pub(crate) mod hash;
pub(crate) mod info;
mod loaded;
pub(crate) mod parse;
pub(crate) mod search;
pub(crate) mod settings;
mod state;
mod table;
#[cfg(test)]
mod tests;
pub(crate) mod text;
mod translation;
pub(crate) mod value;
pub(crate) mod vectors;

use qc_progs::{FTE_NUM_BUILTINS, Game, GameProfile};

pub use error::FteError;
pub use extensions::{Logic, Mvdsv, Offered, Rules, Taken};
use extensions::{MVDSV, RERELEASE};
pub use parse::{Escapes, quoted};
pub use settings::{SECOND_NAMES, written};
pub use state::{FteState, MapKey, MapWord, Versions};
pub use table::Function;
pub use value::EntityWords;
pub use vectors::{Axes, MeshSigns, change_yaw, view_angles};

pub use crate::printf::convert::general;
use crate::table as builtin;

/// QuakeWorld's builtin that takes a number that two builtins ask for (FTEBI-1.2).
const VWEP_MODEL: (&str, usize) = ("precache_vwep_model", 532);

/// What FTE prints when a program gets MVDSV's builtins (FTEBI-1.6).
const MVDSV_ENABLED: &str = "Be aware that MVDSV does not follow standards. Please encourage mod developers to not require pr_imitatemvdsv to be set.\n";

/// What FTE prints when one of MVDSV's numbers is taken (FTEBI-1.6).
const MVDSV_FAILED: &str = "Failed to register all MVDSV builtins\n";

/// One row of `BuiltinList`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Row {
    name: &'static str,
    /// `None` for `PF_Fixme`: a builtin the server does not have.
    function: Option<Function>,
    /// `nqnum`, `qwnum` and `h2num`: its number in each game's own table, 0 for none.
    quake: usize,
    quakeworld: usize,
    hexen2: usize,
    /// `ebfsnum`: its number where the game's own table has nothing, 0 for none.
    extension: usize,
    standing: Standing,
}

/// Whether FTE still offers a row's builtin by its extension number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Standing {
    Current,
    /// `obsolete`: the number is the row's only when no current row has it.
    Obsolete,
}

impl Row {
    /// A row with its numbers in the source's order.
    const fn server(
        name: &'static str,
        function: Option<Function>,
        [quake, quakeworld, hexen2, extension]: [usize; 4],
    ) -> Self {
        Self {
            name,
            function,
            quake,
            quakeworld,
            hexen2,
            extension,
            standing: Standing::Current,
        }
    }

    const fn obsolete(mut self) -> Self {
        self.standing = Standing::Obsolete;
        self
    }

    /// The row's number in the own table of `game`.
    const fn game_number(&self, game: Game) -> usize {
        match game {
            Game::Quake => self.quake,
            Game::QuakeWorld => self.quakeworld,
            Game::Hexen2 => self.hexen2,
        }
    }

    /// Whether the own table of `game` has the row at a number that this project's builtins of the
    /// game reach. The game's own engine has no builtin at an obsolete row's number.
    fn is_games(&self, game: Game) -> bool {
        match self.standing {
            Standing::Current => {}
            Standing::Obsolete => return false,
        }
        let limit = GameProfile::own(game).num_builtins();
        let number = u32::try_from(self.game_number(game)).unwrap_or(u32::MAX);
        number != 0 && limit.is_none_or(|limit| number < limit)
    }

    /// The first row with the name `name` and a function.
    fn named(name: &[u8]) -> Option<&'static Self> {
        let mut rows = table::SERVER.iter();
        rows.find(|row| row.function.is_some() && row.name.as_bytes() == name)
    }
}

impl Function {
    /// The first name that FTE's table has for the function.
    #[must_use]
    pub fn name(self) -> &'static str {
        let mut rows = table::SERVER.iter();
        rows.find(|row| row.function == Some(self))
            .map_or("", |row| row.name)
    }

    /// The number of a re-release builtin in the table that a re-release program has on
    /// QuakeSpasm (RRE-4.1, RRE-4.2).
    const fn rerelease_number(self) -> Option<u32> {
        match self {
            Self::BprintQex => Some(builtin::BPRINT),
            Self::SprintQex => Some(builtin::SPRINT),
            Self::CenterprintQex => Some(builtin::CENTERPRINT),
            Self::FinaleFinishedQex => Some(builtin::FINALE_FINISHED),
            Self::LocalsoundQex => Some(builtin::LOCALSOUND),
            Self::CheckPlayerEXFlagsQex => Some(builtin::CHECK_PLAYER_EX_FLAGS),
            Self::WalkpathtogoalQex => Some(builtin::WALK_PATH_TO_GOAL),
            _ => None,
        }
    }
}

/// What answers a call of a builtin number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// A builtin of FTE's.
    Function {
        /// Which it is.
        function: Function,
        /// Its number in the own table of the program's game, or of the re-release, when that has it.
        game: Option<u32>,
    },
    /// `PF_Fixme`: nothing.
    Missing,
}

impl Answer {
    /// What answers a call of `function` as builtin `number` in a program of `game`.
    fn of(function: Function, number: usize, game: Game) -> Self {
        // The game may have a function at several numbers.
        let own = || {
            let mut rows = table::SERVER
                .iter()
                .filter(|row| row.function == Some(function) && row.is_games(game));
            let first = rows.clone().next();
            let row = rows.find(|row| row.game_number(game) == number).or(first);
            row.and_then(|row| u32::try_from(row.game_number(game)).ok())
        };
        let rerelease = match game {
            Game::Quake => function.rerelease_number(),
            Game::QuakeWorld | Game::Hexen2 => None,
        };
        // id's table has nothing at the number that FTE's has for `PF_Ignore`.
        let game = if function == Function::Ignore {
            None
        } else {
            rerelease.or_else(own)
        };
        Self::Function { function, game }
    }
}

/// Why a builtin that a program declares by name has no number (FTEBI-1.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unnamed {
    /// FTE has no builtin of the name.
    Unknown,
    /// Every number has a builtin.
    NoNumber,
}

/// The function of each builtin number, FTE's `pr_builtin` (FTEBI-1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Numbers {
    /// The game whose program it is.
    game: Game,
    /// By number; `None` is `PF_Fixme`.
    functions: Vec<Option<Function>>,
    /// What answers a call of each number, looked up when the number is set.
    answers: Vec<Answer>,
}

impl Numbers {
    /// The numbers of a program of `game` that is being loaded: none has a builtin.
    #[must_use]
    pub fn new(game: Game) -> Self {
        Self {
            game,
            functions: (0..FTE_NUM_BUILTINS).map(|_| None).collect(),
            answers: (0..FTE_NUM_BUILTINS).map(|_| Answer::Missing).collect(),
        }
    }

    /// `PR_ResetBuiltins`: gives builtins the numbers that a program of the game starts with
    /// (FTEBI-1.2, FTEBI-1.6). The builtins that the program declares by name have theirs by now.
    /// Returns what FTE prints, nothing for most programs.
    pub fn reset(&mut self, rules: Rules) -> &'static str {
        for row in table::SERVER {
            self.set(row.game_number(self.game), row.function);
        }
        let game = self.game;
        let mut enable = |&(name, number): &(&str, usize)| self.enable(name, number, rules.taken);
        let printed = match game {
            Game::QuakeWorld => {
                let _enabled = enable(&VWEP_MODEL);
                match rules.mvdsv {
                    Mvdsv::Not => "",
                    // FTE goes no further than the first one that fails.
                    Mvdsv::Imitated if MVDSV.iter().all(&mut enable) => MVDSV_ENABLED,
                    Mvdsv::Imitated => MVDSV_FAILED,
                }
            }
            Game::Quake | Game::Hexen2 => "",
        };
        match rules.logic {
            Logic::Rerelease => {
                for builtin in &RERELEASE {
                    let _enabled = enable(builtin);
                }
            }
            Logic::Original => {}
        }
        match (rules.logic, rules.offered) {
            (Logic::Rerelease, _) => {}
            (Logic::Original, Offered::Asked) => {}
            (Logic::Original, Offered::AtStart) => self.enable_extensions(),
        }
        printed
    }

    /// Gives each extension number that nothing has yet to the one current row that asks for it, or
    /// to an obsolete row when no current one does (FTEBI-1.2).
    fn enable_extensions(&mut self) {
        // `builtincount`: the current rows that ask for each number.
        let mut askers = vec![0_usize; self.functions.len()];
        for row in table::SERVER {
            if row.standing == Standing::Current
                && row.function.is_some()
                && let Some(count) = askers.get_mut(row.extension)
            {
                *count = count.saturating_add(1);
            }
        }
        for row in table::SERVER {
            let alone = match row.standing {
                Standing::Current => 1,
                Standing::Obsolete => 0,
            };
            if self.function(row.extension).is_none() && askers.get(row.extension) == Some(&alone) {
                self.set(row.extension, row.function);
            }
        }
    }

    /// `PR_EnableEBFSBuiltin`: gives the builtin `name` the number `number`. Whether it has it now.
    fn enable(&mut self, name: &str, number: usize, taken: Taken) -> bool {
        let Some(row) = Row::named(name.as_bytes()) else {
            return false;
        };
        match (taken, self.function(number)) {
            (Taken::Kept, Some(function)) => row.function == Some(function),
            (Taken::Kept, None) | (Taken::Replaced, _) => {
                self.set(number, row.function);
                true
            }
        }
    }

    /// `PR_EnableEBFSBuiltin (name, 0)`: gives the builtin `name` its extension number and returns
    /// the number. It is -1 for a builtin that has none, and 0 when another builtin keeps it or FTE
    /// has no such builtin (FTEBI-8.5).
    pub(crate) fn enable_extension(&mut self, name: &str, taken: Taken) -> i32 {
        let Some(row) = Row::named(name.as_bytes()) else {
            return 0;
        };
        if row.extension == 0 {
            return -1;
        }
        if self.enable(name, row.extension, taken) {
            i32::try_from(row.extension).unwrap_or(0)
        } else {
            0
        }
    }

    /// Number 0 is no builtin's: a row has it for a number it lacks.
    fn set(&mut self, number: usize, function: Option<Function>) {
        if number != 0
            && let Some(slot) = self.functions.get_mut(number)
            && let Some(answer) = self.answers.get_mut(number)
        {
            *slot = function;
            *answer = function.map_or(Answer::Missing, |function| {
                Answer::of(function, number, self.game)
            });
        }
    }

    /// The function of builtin `number`; `None` when the engine has none.
    fn function(&self, number: usize) -> Option<Function> {
        self.functions.get(number).copied().flatten()
    }

    /// Whether the engine has a builtin of number `number` that does something (FTEBI-36.5).
    pub(crate) fn has(&self, number: u32) -> bool {
        let number = usize::try_from(number).ok();
        let function = number.and_then(|number| self.function(number));
        function.is_some_and(|function| function != Function::Ignore)
    }

    /// `PR_EnableEBFSBuiltin`: gives the builtin `name` the number `number`, or its extension
    /// number for 0. Whether the program can use it (FTEBI-36.4).
    ///
    /// FTE writes outside its table for a number that it does not have. Here the answer is no.
    pub(crate) fn enable_at(&mut self, name: &[u8], number: i32, taken: Taken) -> bool {
        let Ok(name) = core::str::from_utf8(name) else {
            return false;
        };
        match usize::try_from(number) {
            Ok(0) => self.enable_extension(name, taken) != 0,
            Ok(number) if number < self.functions.len() => self.enable(name, number, taken),
            Ok(_) | Err(_) => false,
        }
    }

    /// What answers a call of builtin `number`.
    #[must_use]
    pub fn answer(&self, number: u32) -> Answer {
        let answer = usize::try_from(number)
            .ok()
            .and_then(|number| self.answers.get(number));
        answer.copied().unwrap_or(Answer::Missing)
    }

    /// Gives `number` the builtin `name`, as a line of `fte_bimap.txt` asks (FTEBI-1.7). `fixme` takes
    /// away the one that the number has. Whether FTE has the builtin.
    ///
    /// FTE writes past its table for a number that it does not have. Here the line does nothing.
    pub fn remap(&mut self, number: i32, name: &[u8]) -> bool {
        let function = match Row::named(name) {
            Some(row) => row.function,
            None if table::SERVER
                .first()
                .is_some_and(|row| row.name.as_bytes() == name) =>
            {
                None
            }
            None => return false,
        };
        if let Ok(number) = usize::try_from(number) {
            self.set(number, function);
        }
        true
    }

    /// `PR_SSQC_MapNamedBuiltin`: gives the builtin `name` the highest number that is free and
    /// returns it (FTEBI-1.4).
    ///
    /// # Errors
    ///
    /// [`Unnamed`] when the engine has no such builtin, or no number is free.
    pub fn map_named(&mut self, name: &[u8]) -> Result<u32, Unnamed> {
        let row = Row::named(name).ok_or(Unnamed::Unknown)?;
        let number = self
            .functions
            .iter()
            .rposition(Option::is_none)
            .filter(|number| *number != 0)
            .ok_or(Unnamed::NoNumber)?;
        self.set(number, row.function);
        u32::try_from(number).map_err(|_| Unnamed::NoNumber)
    }

    /// The names of the rows whose extension number is `number` (FTEBI-1.5).
    pub(crate) fn listed(number: u32) -> impl Iterator<Item = &'static str> {
        let number = usize::try_from(number).unwrap_or(0);
        let rows = table::SERVER.iter();
        rows.filter(move |row| number != 0 && row.extension == number)
            .map(|row| row.name)
    }
}

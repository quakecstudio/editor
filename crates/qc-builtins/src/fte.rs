// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PR_ResetBuiltins, PR_SSQC_MapNamedBuiltin

//! Which of FTEQW's functions answers each builtin number of a program (FTEBI-1).

pub mod buffers;
pub(crate) mod digest;
pub(crate) mod encoding;
mod error;
pub mod extensions;
pub mod files;
pub mod funstring;
pub(crate) mod guarded;
pub mod hash;
pub mod info;
pub mod loaded;
pub mod parse;
pub mod search;
pub(crate) mod settings;
mod state;
pub mod system;
mod table;
#[cfg(test)]
mod tests;
pub(crate) mod text;
pub mod threads;
pub(crate) mod translation;
pub mod value;
pub mod vectors;

use qc_progs::Game;
use qc_vm::FTE_MAX_PROGS;

use extensions::{Logic, MVDSV, Mvdsv, Offered, RERELEASE, Rules, Taken};

pub use crate::dispatch::fte::{Call, FteHost, Triggers, fixme, written};
pub use crate::printf::general;
pub use error::{Fault, FteError};
pub use state::{FteState, MapOrigin};
pub use table::Function;

/// The numbers `pr_builtin` of the server and `menu_builtins` have, 0 included (FTEBI-1.1).
const SERVER_NUMBERS: usize = 1024;
/// The numbers `csqc_builtin` has.
const CLIENT_NUMBERS: usize = 800;

/// The functions that do what id's do, with the number id's server has each at.
const ID_NUMBERS: &[(Function, u32)] = &[
    (Function::Makevectors, 1),
    (Function::Setorigin, 2),
    (Function::Setmodel, 3),
    (Function::Setsize, 4),
    (Function::Sound, 8),
    (Function::Objerror, 11),
    (Function::Checkclient, 17),
    (Function::PrecacheSound, 19),
    (Function::PrecacheModel, 20),
    (Function::Stuffcmd, 21),
    (Function::Bprint, 23),
    (Function::Sprint, 24),
    (Function::Lightstyle, 35),
    (Function::Aim, 44),
    (Function::Particle, 48),
    (Function::WriteByte, 52),
    (Function::WriteChar, 53),
    (Function::WriteShort, 54),
    (Function::WriteLong, 55),
    (Function::WriteCoord, 56),
    (Function::WriteAngle, 57),
    (Function::WriteString, 58),
    (Function::WriteEntity, 59),
    (Function::PrecacheFile, 68),
    (Function::Makestatic, 69),
    (Function::Changelevel, 70),
    (Function::Centerprint, 73),
    (Function::Ambientsound, 74),
    (Function::Setspawnparms, 78),
];

/// One row of a `BuiltinList`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Row {
    name: &'static str,
    /// `None` for `PF_Fixme`: a builtin the program does not have.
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
    /// A row of the server's table.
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

    /// A row of the client's or the menu's table, which has one number.
    const fn extension(name: &'static str, function: Option<Function>, number: usize) -> Self {
        Self::server(name, function, [0, 0, 0, number])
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
}

/// Which of an engine's programs is run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgramKind {
    /// The game's server, SSQC.
    Server(Game),
    /// The client's, CSQC.
    Client,
    /// The menu's, MenuQC.
    Menu,
}

impl ProgramKind {
    const fn rows(self) -> &'static [Row] {
        match self {
            Self::Server(_) => table::SERVER,
            Self::Client => table::CLIENT,
            Self::Menu => table::MENU,
        }
    }

    /// The names of the builtins that the engine has a function for.
    pub fn builtins(self) -> impl Iterator<Item = &'static str> {
        let rows = self.rows().iter();
        rows.filter(|row| row.function.is_some())
            .map(|row| row.name)
    }

    /// `PR_Configure`'s `max_progs`: how many programs its virtual machine runs at most.
    #[must_use]
    pub const fn most_programs(self) -> usize {
        const MENU: usize = 16;
        match self {
            Self::Server(_) | Self::Client => FTE_MAX_PROGS,
            Self::Menu => MENU,
        }
    }

    /// The file that such a program is in when no setting names another.
    #[must_use]
    pub const fn usual_file(self) -> &'static str {
        match self {
            Self::Server(Game::Quake | Game::Hexen2) => "progs.dat",
            Self::Server(Game::QuakeWorld) => "qwprogs.dat",
            Self::Client => "csprogs.dat",
            Self::Menu => "menu.dat",
        }
    }

    const fn numbers(self) -> usize {
        match self {
            Self::Server(_) | Self::Menu => SERVER_NUMBERS,
            Self::Client => CLIENT_NUMBERS,
        }
    }
}

/// The function of each builtin number, FTE's `pr_builtin` (FTEBI-1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Numbers {
    kind: ProgramKind,
    /// By number; `None` is `PF_Fixme`.
    functions: Vec<Option<Function>>,
}

impl Function {
    /// The number id's server has the function at, for one that does what id's does.
    #[must_use]
    pub fn id_number(self) -> Option<u32> {
        let mut rows = ID_NUMBERS.iter();
        rows.find(|(function, _)| *function == self)
            .map(|(_, number)| *number)
    }
}

impl Default for Numbers {
    /// A program that is not FTEQW's: no number has a function.
    fn default() -> Self {
        Self {
            kind: ProgramKind::Server(Game::Quake),
            functions: Vec::new(),
        }
    }
}

impl Numbers {
    /// `PR_ResetBuiltins`: the numbers a program of `kind` starts with (FTEBI-1.2, FTEBI-1.3).
    #[must_use]
    pub fn new(kind: ProgramKind, rules: Rules) -> Self {
        let mut numbers = Self {
            kind,
            functions: vec![None; kind.numbers()],
        };
        match kind {
            ProgramKind::Server(game) => numbers.number_server(game, rules),
            ProgramKind::Client | ProgramKind::Menu => {
                for row in kind.rows() {
                    numbers.set(row.extension, row.function);
                }
            }
        }
        numbers
    }

    /// FTEBI-1.2: the game's own numbers, then each extension number that nothing has yet and that
    /// one current row alone asks for, or only obsolete rows.
    fn number_server(&mut self, game: Game, rules: Rules) {
        for row in table::SERVER {
            self.set(row.game_number(game), row.function);
        }
        match game {
            Game::QuakeWorld => {
                self.enable("precache_vwep_model", None, Taken::Replaced);
                match rules.mvdsv {
                    Mvdsv::Not => {}
                    Mvdsv::Imitated => self.enable_all(&MVDSV),
                }
            }
            Game::Quake | Game::Hexen2 => {}
        }
        match (rules.logic, rules.offered) {
            (Logic::Rerelease, _) => return self.enable_all(&RERELEASE),
            (Logic::Original, Offered::Asked) => return,
            (Logic::Original, Offered::AtStart) => {}
        }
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

    fn enable_all(&mut self, builtins: &[(&str, usize)]) {
        for (name, number) in builtins {
            self.enable(name, Some(*number), Taken::Replaced);
        }
    }

    /// What the program is.
    #[must_use]
    pub const fn kind(&self) -> ProgramKind {
        self.kind
    }

    /// Whether the engine names the builtin `name` and has no function for it.
    pub(crate) fn lacks(&self, name: &str) -> bool {
        let row = self.kind.rows().iter().find(|row| row.name == name);
        row.is_some_and(|row| row.function.is_none())
    }

    /// `PR_EnableEBFSBuiltin`: gives the builtin `name` the number `asked`, or its extension number
    /// (FTEBI-36.4). Returns the number, -1 for a builtin that has none, and `None` when the table
    /// does not have the builtin or another keeps the number.
    pub(crate) fn enable(&mut self, name: &str, asked: Option<usize>, taken: Taken) -> Option<i32> {
        let row = self.kind.rows().iter();
        let found = row
            .filter(|row| row.function.is_some())
            .find(|row| row.name == name);
        let row = found?;
        let number = asked.unwrap_or(row.extension);
        if number == 0 {
            return Some(-1);
        }
        match (taken, self.function(number)) {
            (Taken::Kept, Some(function)) if Some(function) != row.function => return None,
            _ => self.set(number, row.function),
        }
        i32::try_from(number).ok()
    }

    /// Number 0 is no builtin's: a row has it for a number it lacks.
    fn set(&mut self, number: usize, function: Option<Function>) {
        if number != 0
            && let Some(slot) = self.functions.get_mut(number)
        {
            *slot = function;
        }
    }

    /// The function of builtin `number`; `None` when the engine has none.
    #[must_use]
    pub fn function(&self, number: usize) -> Option<Function> {
        self.functions.get(number).copied().flatten()
    }

    /// The names of the rows whose extension number is `number`, functions or not (FTEBI-1.5).
    pub(crate) fn listed(&self, number: usize) -> impl Iterator<Item = &'static str> {
        let rows = self.kind.rows().iter();
        rows.filter(move |row| number != 0 && row.extension == number)
            .map(|row| row.name)
    }

    /// `PR_SSQC_MapNamedBuiltin`: gives the builtin `name` the highest number that is free and
    /// returns it (FTEBI-1.4). `None` when the engine has no such builtin or no number is free.
    pub fn map_named(&mut self, name: &[u8]) -> Option<usize> {
        let row = self
            .kind
            .rows()
            .iter()
            .find(|row| row.function.is_some() && row.name.as_bytes() == name)?;
        let number = self.functions.iter().rposition(Option::is_none)?;
        self.set(number, row.function);
        (number != 0).then_some(number)
    }
}

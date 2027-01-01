// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_checkextension, PR_CheckForQEx, PR_ResetBuiltins, PR_EnableEBFSBuiltin

//! The extensions that a program can ask FTEQW about (FTEBI-36), and what decides the numbers of its
//! builtins beside its game (FTEBI-1.6).

use qc_progs::{Game, Progs};

use super::table;
use crate::engine_state::Cvars;

/// What an extension asks for before a program has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Needs {
    Nothing,
    /// A game that is not the re-release's.
    Original,
    /// A client that reads its messages.
    Client,
    /// Such a client, and a setting that is not 0.
    Setting(&'static str),
}

/// One extension that a program can ask about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Extension {
    pub(crate) name: &'static str,
    pub(crate) needs: Needs,
    /// The builtins it is made of.
    pub(crate) builtins: &'static [&'static str],
}

impl Extension {
    /// The extension that a program calls `name`, in letters of any case.
    pub(crate) fn named(name: &[u8]) -> Option<&'static Self> {
        let mut extensions = table::EXTENSIONS.iter();
        extensions.find(|extension| extension.name.as_bytes().eq_ignore_ascii_case(name))
    }

    /// The setting that says no to the extension when it is 0.
    pub(crate) fn setting(&self) -> String {
        format!("pr_ext_{}", self.name.to_ascii_lowercase())
    }
}

/// `sv.world.remasterlogic`: whose rules a program is written for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Logic {
    #[default]
    Original,
    /// The re-release's, of October 2021 and later.
    Rerelease,
}

/// The re-release's number for `centerprint`, which is `tracebox` elsewhere.
const RERELEASE_CENTERPRINT: i32 = -90;

const CENTERPRINT: &[u8] = b"centerprint";

impl Logic {
    /// Whose rules `progs`, a program of `game`, is written for.
    #[must_use]
    pub fn of(progs: &Progs<'_>, game: Game) -> Self {
        match game {
            Game::Quake => {}
            Game::QuakeWorld | Game::Hexen2 => return Self::Original,
        }
        let name = |s_name| progs.string(s_name).unwrap_or_default();
        // Function 0 is no function.
        let functions = || progs.functions().iter().skip(1);
        let has = |wanted: &[u8]| functions().any(|function| name(function.s_name) == wanted);
        let is_newer = has(b"ex_centerprint") && !has(CENTERPRINT);
        let is_older = || {
            let mut declared = functions()
                .filter(|function| function.first_statement == RERELEASE_CENTERPRINT)
                .peekable();
            declared.peek().is_some()
                && declared.all(|function| {
                    name(function.s_name)
                        .to_ascii_lowercase()
                        .windows(CENTERPRINT.len())
                        .any(|part| part == CENTERPRINT)
                })
        };
        if is_newer || is_older() {
            Self::Rerelease
        } else {
            Self::Original
        }
    }
}

/// `pr_imitatemvdsv`: whether a QuakeWorld program has MVDSV's builtins at MVDSV's numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mvdsv {
    #[default]
    Not,
    Imitated,
}

/// `pr_compatabilitytest`: when a program has the extensions' numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Offered {
    #[default]
    AtStart,
    /// When it has asked for the extension.
    Asked,
}

/// `pr_overridebuiltins`: what becomes of a number that has a builtin when MVDSV's or the
/// re-release's asks for it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Taken {
    /// The number goes to the one that asks.
    #[default]
    Replaced,
    Kept,
}

impl Taken {
    /// What `pr_overridebuiltins` of `cvars` says. It is 1 until something sets it.
    pub(crate) fn of(cvars: &Cvars) -> Self {
        match cvars.value("pr_overridebuiltins") {
            Some(0.0) => Self::Kept,
            Some(_) | None => Self::Replaced,
        }
    }
}

/// What decides a program's numbers beside its game.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rules {
    /// Whose rules the program is written for.
    pub logic: Logic,
    /// Whether it has MVDSV's builtins.
    pub mvdsv: Mvdsv,
    /// When it has the extensions' numbers.
    pub offered: Offered,
    /// What becomes of a number that is taken.
    pub taken: Taken,
}

impl Rules {
    /// The rules for `progs`, a program of `game`, with the settings `cvars`. A setting that is not
    /// there has FTE's default.
    #[must_use]
    pub fn of(progs: &Progs<'_>, game: Game, cvars: &Cvars) -> Self {
        let value = |name, default: f32| cvars.value(name).unwrap_or(default);
        Self {
            logic: Logic::of(progs, game),
            mvdsv: if value("pr_imitatemvdsv", 0.0) > 0.0 {
                Mvdsv::Imitated
            } else {
                Mvdsv::Not
            },
            offered: if value("pr_compatabilitytest", 0.0) == 0.0 {
                Offered::AtStart
            } else {
                Offered::Asked
            },
            taken: Taken::of(cvars),
        }
    }
}

/// MVDSV's builtins, each with MVDSV's number.
pub(crate) const MVDSV: [(&str, usize); 20] = [
    ("executecommand", 83),
    ("mvdtokenize", 84),
    ("mvdargc", 85),
    ("mvdargv", 86),
    ("teamfield", 87),
    ("substr", 88),
    ("mvdstrcat", 89),
    ("mvdstrlen", 90),
    ("str2byte", 91),
    ("str2short", 92),
    ("mvdnewstr", 93),
    ("mvdfreestr", 94),
    ("conprint", 95),
    ("readcmd", 96),
    ("mvdstrcpy", 97),
    ("strstr", 98),
    ("mvdstrncpy", 99),
    ("logtext", 100),
    ("mvdcalltimeofday", 102),
    ("forcedemoframe", 103),
];

/// The re-release's builtins, each with the re-release's number.
pub(crate) const RERELEASE: [(&str, usize); 15] = [
    ("ex_finaleFinished", 79),
    ("ex_localsound", 80),
    ("ex_draw_point", 81),
    ("ex_draw_line", 82),
    ("ex_draw_arrow", 83),
    ("ex_draw_ray", 84),
    ("ex_draw_circle", 85),
    ("ex_draw_bounds", 86),
    ("ex_draw_worldtext", 87),
    ("ex_draw_sphere", 88),
    ("ex_draw_cylinder", 89),
    ("ex_centerprint", 90),
    ("ex_bprint", 91),
    ("ex_sprint", 92),
    ("checkextension", 99),
];

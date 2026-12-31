// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PR_ResetBuiltins

//! The builtin numbers of a program that FTEQW runs, set as the program loads (FTEBI-1).

use qc_progs::Progs;

use super::World;
use crate::spawn::{ParseRules, Parser, Token};
use crate::user_commands::atoi;

/// The file with which a game gives builtins numbers of its own choice (FTEBI-1.7).
const BUILTIN_MAP: &str = "fte_bimap.txt";

impl World {
    /// Gives the builtins of `progs`, which has just been loaded, their numbers, when FTEQW runs it.
    pub(super) fn number_builtins(&mut self, progs: &Progs<'_>) {
        if !self.profile().runs_fte_vm() {
            return;
        }
        let engine = self.server.builtins.engine_mut();
        engine.number_builtins(progs, &mut self.machine);
        if let Some(map) = (self.server.files)(BUILTIN_MAP)
            && let Some(mut numbers) = engine.fte_numbers.take()
        {
            let mut words = Parser::new(&map, ParseRules::QuakeWorld);
            while let Token::Word(number) = words.next_token() {
                let number = atoi(&number);
                let name = match words.next_token() {
                    Token::Word(name) => name,
                    Token::End => Vec::new(),
                };
                if !numbers.remap(number, &name) {
                    engine.print(format!(
                        "Failed to map builtin {} to {number} specified in {BUILTIN_MAP}\n",
                        String::from_utf8_lossy(&name)
                    ));
                }
            }
            engine.fte_numbers = Some(numbers);
        }
        let printed = core::mem::take(&mut engine.console);
        self.print(printed);
    }
}

#[cfg(test)]
mod tests;

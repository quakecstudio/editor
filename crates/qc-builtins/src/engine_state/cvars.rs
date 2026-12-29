// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cvar.c, Cvar_Set

//! The settings.

use qc_progs::Game;

use crate::info::{HighChars, InfoTable, QuakeWorldInfo};
use crate::math::q_atof;

/// The settings, id's cvars, starting with the texts of DIFF-2.4.
///
/// `skill`, `deathmatch`, `coop` and `teamplay` start at `1`, `0`, `0`, `0`; a scenario's
/// `cvar` line replaces a text. Any other name reads as 0 and `cvar_set` of it changes nothing
/// (BUILTIN-11.8, DIFF-2.4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cvars {
    entries: Vec<(String, String)>,
    /// How many times each setting of `entries`, by its place, has been set: QuakeWorld's
    /// `SV_CheckVars` notices a set by its new `string` pointer, whatever the text (QW-9.4).
    sets: Vec<u32>,
    /// The names of the settings QuakeWorld's server declares serverinfo, `cvar_t`'s `info`
    /// (QW-9.4), which each set copies into the serverinfo of [`Cvars::info`].
    info_names: Vec<String>,
    /// QuakeWorld's info strings (QW-9.1), which `Cvar_Set` writes the serverinfo of; empty
    /// for Quake's server, which has none.
    info: QuakeWorldInfo,
}

impl Default for Cvars {
    fn default() -> Self {
        let entries = vec![
            ("skill".to_string(), "1".to_string()),
            ("deathmatch".to_string(), "0".to_string()),
            ("coop".to_string(), "0".to_string()),
            ("teamplay".to_string(), "0".to_string()),
        ];
        Self {
            sets: vec![0; entries.len()],
            entries,
            info_names: Vec::new(),
            info: QuakeWorldInfo::default(),
        }
    }
}

impl Cvars {
    /// The settings a world of `game` starts from: Quake's four above, those four and
    /// `randomclass`, `registered`, `oem`, `sv_ce_scale` and `sv_ce_max_size` 0 for Hexen II
    /// (H2-2.5), and none for QuakeWorld's, whose server registers
    /// its own table (QW-7.6).
    #[must_use]
    pub fn of(game: Game) -> Self {
        match game {
            Game::Quake => Self::default(),
            Game::Hexen2 => {
                let mut cvars = Self::default();
                for name in [
                    "randomclass",
                    "registered",
                    "oem",
                    "sv_ce_scale",
                    "sv_ce_max_size",
                ] {
                    cvars.entries.push((name.to_owned(), "0".to_owned()));
                    cvars.sets.push(0);
                }
                cvars
            }
            Game::QuakeWorld => Self {
                entries: Vec::new(),
                sets: Vec::new(),
                ..Self::default()
            },
        }
    }

    /// The text of the setting named `name`, or `None` when there is none (BUILTIN-11.7).
    #[must_use]
    pub fn text(&self, name: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    /// The value of the setting named `name`, its text read as id's `Q_atof` reads it into
    /// `cvar->value` (BUILTIN-11.7), or `None` when there is none.
    #[must_use]
    pub fn value(&self, name: &str) -> Option<f32> {
        self.text(name).map(q_atof)
    }

    /// Sets the text of `name` when it is a known setting, else does nothing (BUILTIN-11.8,
    /// DIFF-2.4). Returns whether the setting existed.
    ///
    /// A serverinfo setting's new text goes to the server's info string too, as QuakeWorld's
    /// `Cvar_Set` does it, `if (var->info) Info_SetValueForKey (svs.info, var_name, value,
    /// MAX_SERVERINFO_STRING);` (QW-9.4).
    pub fn set(&mut self, name: &str, value: &str) -> bool {
        let Some(place) = self.entries.iter().position(|(key, _)| key == name) else {
            return false;
        };
        if let Some(entry) = self.entries.get_mut(place) {
            entry.1 = value.to_string();
        }
        if let Some(sets) = self.sets.get_mut(place) {
            *sets = sets.wrapping_add(1);
        }
        if self.is_server_info(name) {
            let high = self.high_chars();
            // A refusal is only printed.
            let _refused = self.info.set_value_for_key(
                InfoTable::Server,
                name.as_bytes(),
                value.as_bytes(),
                high,
            );
        }
        true
    }

    /// Whether `name` is a serverinfo setting, `var->info` (QW-9.4).
    #[must_use]
    pub fn is_server_info(&self, name: &str) -> bool {
        self.info_names.iter().any(|info| info == name)
    }

    /// QuakeWorld's `Cvar_RegisterVariable` of a serverinfo setting (QW-9.4): `name` created
    /// with `value` unless it exists, then set through [`Cvars::set`], which copies it into
    /// the server's info string.
    pub fn create_server_info(&mut self, name: &str, value: &str) {
        if self.text(name).is_some() {
            return;
        }
        self.entries.push((name.to_owned(), String::new()));
        self.sets.push(0);
        self.info_names.push(name.to_owned());
        let _existed = self.set(name, value);
    }

    /// How many times the setting `name` has been set, `None` when there is none: a new
    /// count stands for the new `string` pointer `Cvar_Set` makes (QW-9.4).
    #[must_use]
    pub fn sets(&self, name: &str) -> Option<u32> {
        let place = self.entries.iter().position(|(key, _)| key == name)?;
        self.sets.get(place).copied()
    }

    /// QuakeWorld's info strings (QW-9.1).
    #[must_use]
    pub const fn info(&self) -> &QuakeWorldInfo {
        &self.info
    }

    /// QuakeWorld's info strings, for changing (QW-9.1).
    pub const fn info_mut(&mut self) -> &mut QuakeWorldInfo {
        &mut self.info
    }

    /// Whether a new info pair keeps high characters: `sv_highchars.value`, 0 until the setting
    /// is registered, as id's `cvar_t` starts with no value (QW-9.3).
    #[must_use]
    pub fn high_chars(&self) -> HighChars {
        match self.value("sv_highchars") {
            Some(value) if value != 0.0 => HighChars::Kept,
            Some(_) | None => HighChars::Filtered,
        }
    }

    /// Adds the setting `name` with `value` unless it exists, vkQuake's `Cvar_Create`
    /// (BUILTIN-18.6).
    pub fn create(&mut self, name: &str, value: &str) {
        if self.text(name).is_none() {
            self.entries.push((name.to_owned(), value.to_owned()));
            self.sets.push(0);
        }
    }
}

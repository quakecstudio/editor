// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cvar.c, Cvar_Set
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/cvar.c, Cvar_FindVar, Cvar_LockDefaults_f, Cvar_PurgeDefaults_f, Cvar_Reset_f
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, wildcmp

//! The settings.

use qc_progs::{Game, GameProfile};

use crate::fte::guarded::is_secret;
use crate::fte::settings::first_name;
use crate::info::{HighChars, InfoTable, QuakeWorldInfo};
use crate::math::q_atof;

/// The settings, id's cvars, starting with the texts of DIFF-2.4.
///
/// `skill`, `deathmatch`, `coop` and `teamplay` start at `1`, `0`, `0`, `0`; a scenario's
/// `cvar` line replaces a text. Any other name reads as 0 and `cvar_set` of it changes nothing
/// (BUILTIN-11.8, DIFF-2.4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cvars {
    entries: Vec<Setting>,
    naming: Naming,
    /// The names of the settings that FTE's `seta` keeps from one start of the host to the next,
    /// `CVAR_ARCHIVE` (FTEBI-53.11).
    saved: Vec<String>,
    /// The names of the settings QuakeWorld's server declares serverinfo, `cvar_t`'s `info`
    /// (QW-9.4), which each set copies into the serverinfo of [`Cvars::info`].
    info_names: Vec<String>,
    /// QuakeWorld's info strings (QW-9.1), which `Cvar_Set` writes the serverinfo of; empty
    /// for Quake's server, which has none.
    info: QuakeWorldInfo,
    /// How many times any setting has been set.
    all_sets: u64,
}

/// The settings of FTE's that `cvarreset` leaves alone, `CVAR_NORESET`.
const NEVER_RESET: [&str; 2] = ["cl_warncmd", "fs_game"];

/// Which names a setting is found by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Naming {
    /// Its own.
    Exact,
    /// Its own in any case, or its second one, as FTE finds it (FTEBI-2.8, FTEBI-8.2).
    Fteqw,
}

impl Naming {
    const fn of(profile: GameProfile) -> Self {
        if profile.starts_as_fte() {
            Self::Fteqw
        } else {
            Self::Exact
        }
    }
}

/// One setting, `cvar_t`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setting {
    name: String,
    text: String,
    /// The text that `cvarreset` gives back, FTE's `defaultstr` (FTEBI-53.4).
    first: String,
    maker: Maker,
    access: Access,
    /// How many times it has been set: QuakeWorld's `SV_CheckVars` notices a set by its new
    /// `string` pointer, whatever the text (QW-9.4).
    sets: u32,
}

/// Who made a setting.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Maker {
    /// The engine, with this text, FTE's `enginevalue`.
    Engine(String),
    /// The game: its program, or its configuration with the console's `set`.
    Game,
}

/// Whether a program may read a setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// It may.
    Open,
    /// `CVAR_NOUNSAFEEXPAND`: it may not (FTEBI-8.6).
    Private,
}

impl Setting {
    /// The setting `name` that the engine makes with `value`.
    fn engines(name: &str, value: &str) -> Self {
        Self {
            maker: Maker::Engine(value.to_owned()),
            ..Self::games(name, value, Access::Open)
        }
    }

    /// The setting `name` that the game makes with `value`.
    fn games(name: &str, value: &str, access: Access) -> Self {
        Self {
            name: name.to_owned(),
            text: value.to_owned(),
            first: value.to_owned(),
            maker: Maker::Game,
            access,
            sets: 0,
        }
    }

    /// The name that it was made with.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// What it is now.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The text that `cvarreset` gives back.
    #[must_use]
    pub fn first(&self) -> &str {
        &self.first
    }

    /// Whether the engine made it.
    #[must_use]
    pub const fn is_engines(&self) -> bool {
        match self.maker {
            Maker::Engine(_) => true,
            Maker::Game => false,
        }
    }

    /// Whether a program may not read it (FTEBI-8.6).
    #[must_use]
    pub fn is_hidden(&self) -> bool {
        match self.access {
            Access::Private => true,
            Access::Open => is_secret(&self.name),
        }
    }
}

impl Default for Cvars {
    fn default() -> Self {
        let entries = [
            ("skill", "1"),
            ("deathmatch", "0"),
            ("coop", "0"),
            ("teamplay", "0"),
        ];
        Self {
            entries: entries
                .map(|(name, value)| Setting::engines(name, value))
                .to_vec(),
            naming: Naming::Exact,
            saved: Vec::new(),
            info_names: Vec::new(),
            info: QuakeWorldInfo::default(),
            all_sets: 0,
        }
    }
}

impl Cvars {
    /// The settings of a program that runs as `profile` on its own: Quake's four above.
    #[must_use]
    pub fn on_its_own(profile: GameProfile) -> Self {
        Self {
            naming: Naming::of(profile),
            info: QuakeWorldInfo::of(profile),
            ..Self::default()
        }
    }

    /// The settings a world of `profile` starts from: Quake's four above, those four and
    /// `randomclass`, `registered`, `oem`, `sv_ce_scale` and `sv_ce_max_size` 0 for Hexen II
    /// (H2-2.5), and none for QuakeWorld's, whose server registers
    /// its own table (QW-7.6).
    #[must_use]
    pub fn of(profile: GameProfile) -> Self {
        match profile.game() {
            Game::Quake => Self::on_its_own(profile),
            Game::Hexen2 => {
                let mut cvars = Self::on_its_own(profile);
                for name in [
                    "randomclass",
                    "registered",
                    "oem",
                    "sv_ce_scale",
                    "sv_ce_max_size",
                ] {
                    cvars.create(name, "0");
                }
                cvars
            }
            Game::QuakeWorld => Self {
                entries: Vec::new(),
                ..Self::on_its_own(profile)
            },
        }
    }

    /// Every setting, in the order they were made.
    #[must_use]
    pub fn all(&self) -> &[Setting] {
        &self.entries
    }

    /// Where the setting named `name` is, `Cvar_FindVar`.
    fn place(&self, name: &str) -> Option<usize> {
        let place = |wanted: &str| {
            self.entries.iter().position(|setting| match self.naming {
                Naming::Exact => setting.name == wanted,
                Naming::Fteqw => setting.name.eq_ignore_ascii_case(wanted),
            })
        };
        place(name).or_else(|| match self.naming {
            Naming::Exact => None,
            Naming::Fteqw => place(first_name(name)?),
        })
    }

    /// The setting named `name`.
    #[must_use]
    pub fn setting(&self, name: &str) -> Option<&Setting> {
        self.entries.get(self.place(name)?)
    }

    /// The text of the setting named `name`, or `None` when there is none (BUILTIN-11.7).
    #[must_use]
    pub fn text(&self, name: &str) -> Option<&str> {
        self.setting(name).map(|setting| setting.text.as_str())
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
        let place = self.place(name);
        let Some(setting) = place.and_then(|place| self.entries.get_mut(place)) else {
            return false;
        };
        value.clone_into(&mut setting.text);
        setting.sets = setting.sets.wrapping_add(1);
        self.all_sets = self.all_sets.wrapping_add(1);
        if let Some(name) = self.server_info_name(name).map(str::to_owned) {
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

    /// The name that the serverinfo setting `name` was made with, `None` when it is no serverinfo
    /// setting, `var->info` (QW-9.4).
    #[must_use]
    pub fn server_info_name(&self, name: &str) -> Option<&str> {
        let name = self.setting(name)?.name();
        let is_info = self.info_names.iter().any(|info| info == name);
        is_info.then_some(name)
    }

    /// QuakeWorld's `Cvar_RegisterVariable` of a serverinfo setting (QW-9.4): `name` created
    /// with `value` unless it exists, then set through [`Cvars::set`], which copies it into
    /// the server's info string.
    pub fn create_server_info(&mut self, name: &str, value: &str) {
        if self.text(name).is_some() {
            return;
        }
        self.entries.push(Setting::engines(name, value));
        self.tell_clients(name);
    }

    /// Makes the setting `name`, which there is, a serverinfo one: its text goes into the server's
    /// info string, now and each time it is set (QW-9.4).
    pub fn tell_clients(&mut self, name: &str) {
        self.info_names.push(name.to_owned());
        if let Some(text) = self.text(name).map(str::to_owned) {
            let _existed = self.set(name, &text);
        }
    }

    /// How many times the setting `name` has been set, `None` when there is none: a new
    /// count stands for the new `string` pointer `Cvar_Set` makes (QW-9.4).
    #[must_use]
    pub fn sets(&self, name: &str) -> Option<u32> {
        self.setting(name).map(|setting| setting.sets)
    }

    /// How many times any setting has been set: with the same count, each has the text it had.
    #[must_use]
    pub const fn all_sets(&self) -> u64 {
        self.all_sets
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
    /// is registered, as id's `cvar_t` starts with no value (QW-9.3). FTEQW's keeps every byte
    /// (FTEBI-34.2).
    #[must_use]
    pub fn high_chars(&self) -> HighChars {
        match (self.naming, self.value("sv_highchars")) {
            (Naming::Fteqw, _) => HighChars::Kept,
            (Naming::Exact, Some(value)) if value != 0.0 => HighChars::Kept,
            (Naming::Exact, Some(_) | None) => HighChars::Filtered,
        }
    }

    /// Adds the setting `name` with `value` unless it exists, vkQuake's `Cvar_Create`
    /// (BUILTIN-18.6).
    pub fn create(&mut self, name: &str, value: &str) {
        if self.text(name).is_none() {
            self.entries.push(Setting::engines(name, value));
        }
    }

    /// Adds the setting `name` of the game's own with `value` unless it exists, as FTE's `set` does
    /// (FTEBI-53.11) and its builtins do (FTEBI-8.1, FTEBI-8.3). Whether it was added.
    pub fn create_for_game(&mut self, name: &str, value: &str, access: Access) -> bool {
        let is_new = self.setting(name).is_none();
        if is_new {
            self.entries.push(Setting::games(name, value, access));
        }
        is_new
    }

    /// Keeps the setting `name` from one start of the host to the next, as FTE's `seta` does
    /// (FTEBI-53.11).
    pub fn save(&mut self, name: &str) {
        let name = self.setting(name).map_or(name, Setting::name).to_owned();
        if !self.saved.contains(&name) {
            self.saved.push(name);
        }
    }

    /// The names of the settings given to [`Cvars::save`], in order.
    #[must_use]
    pub fn saved(&self) -> &[String] {
        &self.saved
    }

    /// `cvar_lockdefaults`: what each setting is now is what [`Cvars::resets`] gives back
    /// (FTEBI-53.4).
    pub fn lock_defaults(&mut self) {
        for setting in &mut self.entries {
            setting.first.clone_from(&setting.text);
        }
    }

    /// `cvar_purgedefaults`: what the engine made each of its settings with is what
    /// [`Cvars::resets`] gives back (FTEBI-53.4).
    pub fn purge_defaults(&mut self) {
        for setting in &mut self.entries {
            if let Maker::Engine(value) = &setting.maker {
                setting.first.clone_from(value);
            }
        }
    }

    /// The settings that `cvarreset` changes for `pattern`, each with the text to give it: those
    /// whose names fit the pattern and that are not at that text (FTEBI-53.4).
    #[must_use]
    pub fn resets(&self, pattern: &[u8]) -> Vec<(String, String)> {
        self.entries
            .iter()
            .filter(|setting| {
                setting.text != setting.first
                    && !NEVER_RESET.contains(&setting.name.as_str())
                    && wildcmp(pattern, setting.name.as_bytes())
            })
            .map(|setting| (setting.name.clone(), setting.first.clone()))
            .collect()
    }
}

/// Whether `text` fits `pattern`, in any case. In the pattern `?` is any character, and `*` any
/// number of them up to a slash.
pub(crate) fn wildcmp(pattern: &[u8], text: &[u8]) -> bool {
    let (mut wild, mut rest) = (pattern, text);
    while let [byte, after @ ..] = rest {
        match wild {
            [b'*', next @ ..] if matches!(byte, b'/' | b'\\') => wild = next,
            [b'*', next @ ..] if wildcmp(next, rest) => return true,
            [b'*', ..] => rest = after,
            [letter, next @ ..] if letter.eq_ignore_ascii_case(byte) || *letter == b'?' => {
                wild = next;
                rest = after;
            }
            _ => return false,
        }
    }
    wild.iter().all(|byte| *byte == b'*')
}

#[cfg(test)]
mod tests;

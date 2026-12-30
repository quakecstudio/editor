// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cvar.c, Cvar_Set
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/cvar.c, Cvar_LockDefaults_f, Cvar_PurgeDefaults_f, Cvar_Reset_f

//! The settings.

use qc_progs::Game;

use crate::fte::buffers::wildcmp;
use crate::fte::settings::OTHER_NAMES;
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
    /// How a name finds its setting.
    letters: Letters,
    /// The names of the settings QuakeWorld's server declares serverinfo, `cvar_t`'s `info`
    /// (QW-9.4), which each set copies into the serverinfo of [`Cvars::info`].
    info_names: Vec<String>,
    /// QuakeWorld's info strings (QW-9.1), which `Cvar_Set` writes the serverinfo of; empty
    /// for Quake's server, which has none.
    info: QuakeWorldInfo,
    /// How many times any setting has been set.
    sets: u64,
    /// What FTEQW's settings start at.
    starting: Starting,
}

/// Who gives FTEQW's settings the values that differ from one game to the next (FTEBI-2.1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Starting {
    /// They are those of the game that the program is for.
    #[default]
    OfTheGame,
    /// The host's first commands set them, as the game's manifest says (FS-7.4).
    ByTheHost,
}

/// One setting, `cvar_t`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setting {
    name: String,
    text: String,
    /// The text it goes back to, `defaultstr`: the one it was made with, until
    /// [`Cvars::lock_defaults`].
    first: String,
    /// The text that the engine made it with, `enginevalue`. A setting that something else made
    /// has none.
    engines: Option<String>,
    maker: Maker,
    /// How many times it has been set: QuakeWorld's `SV_CheckVars` notices a set by its new
    /// `string` pointer, whatever the text (QW-9.4).
    sets: u32,
}

/// Who made a setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Maker {
    Engine,
    /// The program, by `registercvar` or by its first use of the name (FTEBI-8.1).
    Program(Registered),
    /// `set` at the console, of a name that no setting had.
    Player,
}

/// How a program made a setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Registered {
    /// `registercvar`, with what it asked for.
    Asked(Asked),
    /// The first use of a name that no setting had.
    ByUse,
}

/// The flags of `registercvar` that FTE keeps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Asked {
    /// `CVAR_ARCHIVE`: the player's settings file has it.
    pub saved: bool,
    /// `CVAR_NOUNSAFEEXPAND`: no program may read it.
    pub private: bool,
}

/// Whether the letters of a setting's name must match in case.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Letters {
    /// id's `Cvar_FindVar`.
    #[default]
    Exact,
    /// FTE's.
    AnyCase,
}

impl Setting {
    fn new(name: &str, text: &str, maker: Maker) -> Self {
        Self {
            name: name.to_owned(),
            text: text.to_owned(),
            first: text.to_owned(),
            engines: match maker {
                Maker::Engine => Some(text.to_owned()),
                Maker::Program(_) | Maker::Player => None,
            },
            maker,
            sets: 0,
        }
    }

    /// Its name, as it was made.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Its text.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The text it goes back to when it is reset.
    #[must_use]
    pub fn first(&self) -> &str {
        &self.first
    }

    /// `CVAR_NOUNSAFEEXPAND`: whether no program may read it (FTEBI-8.4).
    #[must_use]
    pub const fn is_private(&self) -> bool {
        match self.maker {
            Maker::Program(Registered::Asked(asked)) => asked.private,
            Maker::Program(Registered::ByUse) | Maker::Engine | Maker::Player => false,
        }
    }

    /// Who made it.
    #[must_use]
    pub const fn maker(&self) -> Maker {
        self.maker
    }
}

impl Default for Cvars {
    fn default() -> Self {
        let entries = [
            ("skill", "1"),
            ("deathmatch", "0"),
            ("coop", "0"),
            ("teamplay", "0"),
        ]
        .map(|(name, text)| Setting::new(name, text, Maker::Engine))
        .to_vec();
        Self {
            entries,
            letters: Letters::Exact,
            info_names: Vec::new(),
            info: QuakeWorldInfo::default(),
            sets: 0,
            starting: Starting::default(),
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
                    cvars.create(name, "0");
                }
                cvars
            }
            Game::QuakeWorld => Self {
                entries: Vec::new(),
                ..Self::default()
            },
        }
    }

    /// Where the setting `name` is, `Cvar_FindVar`.
    fn place(&self, name: &str) -> Option<usize> {
        let place = |name: &str| {
            self.entries.iter().position(|entry| match self.letters {
                Letters::Exact => entry.name == name,
                Letters::AnyCase => entry.name.eq_ignore_ascii_case(name),
            })
        };
        place(name).or_else(|| match self.letters {
            Letters::Exact => None,
            Letters::AnyCase => {
                let mut names = OTHER_NAMES.iter();
                let (_, stands_for) = names.find(|(other, _)| other.eq_ignore_ascii_case(name))?;
                place(stands_for)
            }
        })
    }

    /// Makes FTEQW's setting `name`, which starts at `value`. One that the game's own server made
    /// starts there too: it changes unless something has set it (FTEBI-2.7).
    pub(crate) fn start(&mut self, name: &str, value: &str) {
        self.create(name, value);
        let place = self.place(name);
        if let Some(setting) = place.and_then(|place| self.entries.get_mut(place)) {
            if setting.text == setting.first {
                value.clone_into(&mut setting.text);
            }
            value.clone_into(&mut setting.first);
            setting.engines = Some(value.to_owned());
        }
    }

    /// Whether FTEQW's settings have started: their names match in any case from then on.
    pub(crate) fn has_started(&self) -> bool {
        self.letters == Letters::AnyCase
    }

    /// Lets FTEQW's other names stand for their settings. A setting of id's that has one goes, and
    /// what it was set to is the other's (FTEBI-2.8).
    pub(crate) fn join_names(&mut self) {
        for (other, name) in OTHER_NAMES {
            let place = self.entries.iter().position(|entry| entry.name == other);
            let Some(setting) = place.map(|place| self.entries.remove(place)) else {
                continue;
            };
            if setting.text != setting.first {
                let _existed = self.set(name, &setting.text);
            }
        }
    }

    /// Lets `starting` say what the settings start at that differ from one game to the next.
    pub const fn start_as(&mut self, starting: Starting) {
        self.starting = starting;
    }

    /// What [`Self::start_as`] was last given.
    #[must_use]
    pub const fn starting(&self) -> Starting {
        self.starting
    }

    /// `cvar_lockdefaults`: what each setting is now is what it goes back to (FTEBI-53.4).
    pub fn lock_defaults(&mut self) {
        for setting in &mut self.entries {
            setting.first.clone_from(&setting.text);
        }
    }

    /// `cvar_purgedefaults`: each setting of the engine's goes back to what the engine made it with
    /// (FTEBI-53.4).
    pub fn purge_defaults(&mut self) {
        for setting in &mut self.entries {
            if let Some(engines) = &setting.engines {
                setting.first.clone_from(engines);
            }
        }
    }

    /// `cvarreset`: the settings whose names fit `pattern`, in small letters, go back to
    /// [`Setting::first`].
    pub fn reset(&mut self, pattern: &[u8]) {
        for place in 0..self.entries.len() {
            let changed = self.entries.get(place).filter(|setting| {
                setting.text != setting.first
                    && wildcmp(pattern, setting.name.to_ascii_lowercase().as_bytes())
            });
            if let Some((name, first)) = changed.map(|had| (had.name.clone(), had.first.clone())) {
                let _existed = self.set(&name, &first);
            }
        }
    }

    /// Lets the names of settings match as `letters` says from now on.
    pub const fn match_letters(&mut self, letters: Letters) {
        self.letters = letters;
    }

    /// Every setting, in the order made.
    #[must_use]
    pub fn all(&self) -> &[Setting] {
        &self.entries
    }

    /// The setting named `name`.
    #[must_use]
    pub fn setting(&self, name: &str) -> Option<&Setting> {
        self.entries.get(self.place(name)?)
    }

    /// The text of the setting named `name`, or `None` when there is none (BUILTIN-11.7).
    #[must_use]
    pub fn text(&self, name: &str) -> Option<&str> {
        self.setting(name).map(Setting::text)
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
        let Some(entry) = self
            .place(name)
            .and_then(|place| self.entries.get_mut(place))
        else {
            return false;
        };
        value.clone_into(&mut entry.text);
        entry.sets = entry.sets.wrapping_add(1);
        self.sets = self.sets.wrapping_add(1);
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
        self.create(name, "");
        self.info_names.push(name.to_owned());
        let _existed = self.set(name, value);
    }

    /// How many times the setting `name` has been set, `None` when there is none: a new
    /// count stands for the new `string` pointer `Cvar_Set` makes (QW-9.4).
    #[must_use]
    pub fn sets(&self, name: &str) -> Option<u32> {
        self.setting(name).map(|setting| setting.sets)
    }

    /// How many times any setting has been set: while this is the same, every setting is.
    #[must_use]
    pub const fn all_sets(&self) -> u64 {
        self.sets
    }

    /// The names that find the setting `name`: its own and FTEQW's other one, `name2`.
    #[must_use]
    pub fn names_of(&self, name: &str) -> Vec<String> {
        let other = OTHER_NAMES
            .iter()
            .find(|(_, stands_for)| *stands_for == name);
        let other = other.map(|(other, _)| (*other).to_owned());
        core::iter::once(name.to_owned()).chain(other).collect()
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
        let _made = self.make(name, value, Maker::Engine);
    }

    /// As [`Self::create`], for `maker`; returns whether it made one.
    pub fn make(&mut self, name: &str, value: &str, maker: Maker) -> bool {
        let new = self.place(name).is_none();
        if new {
            self.entries.push(Setting::new(name, value, maker));
        }
        new
    }
}

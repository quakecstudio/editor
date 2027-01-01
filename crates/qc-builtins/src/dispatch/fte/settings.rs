// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PF_Cvar_FindOrGet, PF_cvar_string, PF_cvar_defstring, PF_cvar_description, PF_cvar_type, PF_cvar_set, PF_cvar_setf, PF_registercvar
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_cvar
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/cvar.c, Cvar_SetValue, Cvar_Get2

//! The builtins that read and set the engine's settings (FTEBI-8).

use qc_vm::convert::{float_to_int, int_to_float};

use super::{Call, Outcome};
use crate::engine_state::{Access, MapOrigin, Setting};
use crate::error::BuiltinError;
use crate::fte::guarded::{is_only_players, is_read_only};
use crate::fte::settings::REFUSED;
use crate::fte::{Function, Taken};

/// `CVAR_TYPEFLAG_*`, what `cvar_type` tells.
const EXISTS: i32 = 1;
const SAVED: i32 = 2;
const PRIVATE: i32 = 4;
const ENGINE: i32 = 8;
const READ_ONLY: i32 = 32;

/// The flags of `registercvar`, DarkPlaces' own.
const ASK_CHEAT: i32 = 1 << 4;
const ASK_SAVED: i32 = 1 << 5;
const ASK_SERVERINFO: i32 = 1 << 8;
const ASK_USERINFO: i32 = 1 << 9;
const ASK_PRIVATE: i32 = 1 << 11;

/// The settings whose first use gives them a value.
fn value_by_use(name: &str) -> &'static str {
    match name {
        "sv_maxairspeed" => "30",
        "sv_jumpvelocity" => "270",
        _ => "",
    }
}

/// `"%f"` without the zeros at its end.
fn written(value: f32) -> String {
    let text = format!("{value:.6}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// `!var->ival`.
fn is_off(value: f32) -> bool {
    float_to_int(value) == 0
}

impl Call<'_, '_, '_> {
    /// Answers the functions of this module.
    pub(super) fn settings(&mut self, function: Function) -> Option<Outcome> {
        Some(match function {
            Function::Cvar => self.cvar(),
            Function::CvarString => self.cvar_text(|setting| Some(setting.text().to_owned())),
            Function::CvarDefstring => self.cvar_text(|setting| Some(setting.first().to_owned())),
            // The program's own have none, and the engine's are not kept.
            Function::CvarDescription => self.cvar_text(|_| None),
            Function::CvarType => self.cvar_type(),
            Function::CvarSet => self.cvar_set(),
            Function::CvarSetf => self.cvar_setf(),
            Function::Registercvar => self.registercvar(),
            _ => return None,
        })
    }

    /// The name in parameter `n`.
    fn name(&mut self, n: u16) -> Result<String, BuiltinError> {
        Ok(String::from_utf8_lossy(&self.string(n)?).into_owned())
    }

    /// `PF_Cvar_FindOrGet`: the setting, made when there is none; `None` for a name that may be
    /// none's (FTEBI-8.1).
    fn found_or_made(&mut self, name: &str) -> Option<Setting> {
        let makes = self.engine.cvars.value("pr_autocreatecvars");
        let makes = !makes.is_some_and(is_off);
        if self.engine.cvars.setting(name).is_none() && makes {
            if name.is_empty() || name.bytes().any(|byte| REFUSED.contains(&byte)) {
                self.engine
                    .print(format!("^&C0Unable to create QC Cvar {name}\n").as_bytes());
                return None;
            }
            let value = value_by_use(name);
            self.engine.cvars.create_for_game(name, value, Access::Open);
            self.engine
                .print_for_developer(format!("^3Created QC Cvar {name}\n").as_bytes());
        }
        self.engine.cvars.setting(name).cloned()
    }

    /// `PF_cvar` (FTEBI-8.5).
    fn cvar(&mut self) -> Outcome {
        let name = self.name(0)?;
        let builtin = match name.as_str() {
            "pr_checkextension" if self.engine.cvars.value(&name).is_some_and(is_off) => {
                return self.return_float(0.0);
            }
            "pr_checkextension" => "checkextension",
            "pr_builtin_find" => "builtin_find",
            "pr_map_builtin" => "map_builtin",
            // FTEBI-48.2: this asks whose map the level is.
            "halflifebsp" => {
                let is_half_lifes = match self.engine.map_origin {
                    MapOrigin::Quake => 0.0,
                    MapOrigin::HalfLife => 1.0,
                };
                return self.return_float(is_half_lifes);
            }
            _ => return self.cvar_value(&name),
        };
        let taken = Taken::of(&self.engine.cvars);
        let numbers = self.engine.fte_numbers.as_mut();
        let number = numbers.map_or(0, |numbers| numbers.enable_extension(builtin, taken));
        self.return_float(int_to_float(number))
    }

    fn cvar_value(&mut self, name: &str) -> Outcome {
        let setting = self
            .found_or_made(name)
            .filter(|setting| !setting.is_hidden());
        let value = setting.and_then(|setting| self.engine.cvars.value(setting.name()));
        self.return_float(value.unwrap_or(0.0))
    }

    /// The text `read` takes from the setting parameter 0 names; no string when it has none.
    fn cvar_text(&mut self, read: impl FnOnce(&Setting) -> Option<String>) -> Outcome {
        let name = self.name(0)?;
        self.text_of_setting(&name, read)
    }

    fn text_of_setting(
        &mut self,
        name: &str,
        read: impl FnOnce(&Setting) -> Option<String>,
    ) -> Outcome {
        let text = self
            .found_or_made(name)
            .filter(|setting| !setting.is_hidden())
            .and_then(|setting| read(&setting));
        match text {
            Some(text) => self.return_string(text.into_bytes()),
            None => self.return_int(0),
        }
    }

    /// `PF_cvar_type` (FTEBI-8.4).
    fn cvar_type(&mut self) -> Outcome {
        let name = self.name(0)?;
        let cvars = &self.engine.cvars;
        let Some(setting) = cvars.setting(&name) else {
            return self.return_float(0.0);
        };
        let name = setting.name();
        let told = [
            (SAVED, cvars.saved().iter().any(|saved| saved == name)),
            (PRIVATE, setting.is_hidden() || is_only_players(name)),
            (ENGINE, setting.is_engines()),
            (READ_ONLY, is_read_only(name)),
        ];
        let bits = told.iter().filter(|(_, has)| *has);
        let bits = bits.fold(EXISTS, |bits, (bit, _)| bits | bit);
        self.return_float(int_to_float(bits))
    }

    fn cvar_set(&mut self) -> Outcome {
        let (name, value) = (self.name(0)?, self.name(1)?);
        self.store(&name, &value)
    }

    fn cvar_setf(&mut self) -> Outcome {
        let (name, value) = (self.name(0)?, self.float(1)?);
        self.store(&name, &written(value))
    }

    /// Sets the setting `name`, which is made when there is none (FTEBI-8.1, FTEBI-8.7).
    fn store(&mut self, name: &str, value: &str) -> Outcome {
        let Some(setting) = self.found_or_made(name) else {
            return Ok(());
        };
        let name = setting.name();
        if is_read_only(name) {
            self.engine.print(format!("variable {name} is readonly\n"));
        } else if !is_only_players(name) {
            self.engine.cvar_set(name, value)?;
        }
        Ok(())
    }

    /// The value is read only when the program gives flags too (FTEBI-8.3).
    fn registercvar(&mut self) -> Outcome {
        let name = self.name(0)?;
        let (value, flags) = if self.argc() > 2 {
            (self.name(1)?, self.whole(2)?)
        } else {
            (String::new(), 0)
        };
        let known = ASK_CHEAT | ASK_SAVED | ASK_SERVERINFO | ASK_USERINFO | ASK_PRIVATE;
        let unknown = flags & !known;
        if unknown != 0 {
            self.engine.print(format!(
                "^&E0WARNING: Unknown flags passed to registercvar(\"{name}\", \"{value}\", {unknown:x})\n"
            ));
        }
        let refused = name.is_empty() || name.bytes().any(|byte| REFUSED.contains(&byte));
        let access = if flags & ASK_PRIVATE == 0 {
            Access::Open
        } else {
            Access::Private
        };
        let cvars = &mut self.engine.cvars;
        let made = !refused && cvars.create_for_game(&name, &value, access);
        if made && flags & ASK_SAVED != 0 {
            cvars.save(&name);
        }
        if made && flags & ASK_SERVERINFO != 0 {
            cvars.tell_clients(&name);
        }
        self.return_float(if made { 1.0 } else { 0.0 })
    }
}

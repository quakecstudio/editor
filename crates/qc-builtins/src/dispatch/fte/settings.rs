// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PF_Cvar_FindOrGet, PF_cvar_string, PF_cvars_haveunsaved, PF_cvar_defstring, PF_cvar_description, PF_cvar_type, PF_cvar_set, PF_cvar_setf, PF_registercvar
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_cvar
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/cvar.c, Cvar_SetValue, Cvar_Get2

//! The builtins that read and set the engine's settings (FTEBI-8).

use qc_vm::convert::{float_to_int, int_to_float};

use super::{Call, Outcome};
use crate::engine_state::{Asked, Maker, Registered, Setting};
use crate::error::BuiltinError;
use crate::fte::guarded::{is_only_players, is_secret};
use crate::fte::settings::REFUSED;
use crate::fte::{Function, MapOrigin, ProgramKind};

/// `CVAR_TYPEFLAG_*`, what `cvar_type` tells.
const EXISTS: i32 = 1;
const SAVED: i32 = 2;
const PRIVATE: i32 = 4;
const ENGINE: i32 = 8;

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
#[must_use]
pub fn written(value: f32) -> String {
    let text = format!("{value:.6}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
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
            // The host saves the player's settings as they change.
            Function::CvarsHaveunsaved => self.return_float(0.0),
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
        let makes = float_to_int(self.setting("pr_autocreatecvars")) != 0;
        if self.engine().cvars.setting(name).is_none() && makes {
            if name.is_empty() || name.bytes().any(|byte| REFUSED.contains(&byte)) {
                self.print(format!("^&C0Unable to create QC Cvar {name}\n").as_bytes());
                return None;
            }
            self.engine()
                .cvars
                .make(name, value_by_use(name), Maker::Program(Registered::ByUse));
            self.developer_print(format!("^3Created QC Cvar {name}\n").as_bytes());
        }
        self.engine().cvars.setting(name).cloned()
    }

    fn cvar(&mut self) -> Outcome {
        let name = self.name(0)?;
        match self.engine().fte.numbers.kind() {
            ProgramKind::Server(_) => {}
            ProgramKind::Client | ProgramKind::Menu => return self.cvar_value(&name),
        }
        let builtin = match name.as_str() {
            "pr_checkextension" => Some("checkextension"),
            "pr_builtin_find" => Some("builtin_find"),
            "pr_map_builtin" => Some("map_builtin"),
            _ => None,
        };
        if let Some(builtin) = builtin {
            let taken = self.taken();
            let numbers = &mut self.engine().fte.numbers;
            let number = numbers.enable(builtin, None, taken).unwrap_or(0);
            return self.return_float(int_to_float(number));
        }
        // FTEBI-48.2: this asks whose map the level is.
        if name == "halflifebsp" {
            let is_one = match self.engine().fte.map {
                MapOrigin::Ordinary => 0.0,
                MapOrigin::HalfLife => 1.0,
            };
            return self.return_float(is_one);
        }
        self.cvar_value(&name)
    }

    pub(super) fn cvar_value(&mut self, name: &str) -> Outcome {
        let setting = self
            .found_or_made(name)
            .filter(|setting| !setting.is_private() && !is_secret(setting.name()));
        let value = setting.and_then(|setting| self.engine().cvars.value(setting.name()));
        self.return_float(value.unwrap_or(0.0))
    }

    /// The text `read` takes from the setting parameter 0 names; no string when it has none.
    fn cvar_text(&mut self, read: impl FnOnce(&Setting) -> Option<String>) -> Outcome {
        let name = self.name(0)?;
        self.text_of_setting(&name, read)
    }

    pub(super) fn text_of_setting(
        &mut self,
        name: &str,
        read: impl FnOnce(&Setting) -> Option<String>,
    ) -> Outcome {
        let text = self
            .found_or_made(name)
            .filter(|setting| !setting.is_private() && !is_secret(setting.name()))
            .and_then(|setting| read(&setting));
        match text {
            Some(text) => self.return_string(text.into_bytes()),
            None => self.return_int(0),
        }
    }

    fn cvar_type(&mut self) -> Outcome {
        let name = self.name(0)?;
        let Some(setting) = self.engine().cvars.setting(&name) else {
            return self.return_float(0.0);
        };
        let mut told = EXISTS;
        match setting.maker() {
            Maker::Engine => told |= ENGINE,
            Maker::Program(Registered::ByUse) | Maker::Player => {}
            Maker::Program(Registered::Asked(asked)) => {
                if asked.saved {
                    told |= SAVED;
                }
                if asked.private {
                    told |= PRIVATE;
                }
            }
        }
        if is_only_players(&name) || is_secret(&name) {
            told |= PRIVATE;
        }
        self.return_float(int_to_float(told))
    }

    fn cvar_set(&mut self) -> Outcome {
        let (name, value) = (self.name(0)?, self.name(1)?);
        self.store(&name, &value)
    }

    fn cvar_setf(&mut self) -> Outcome {
        let (name, value) = (self.name(0)?, self.float(1)?);
        self.store(&name, &written(value))
    }

    pub(super) fn store(&mut self, name: &str, value: &str) -> Outcome {
        if self.found_or_made(name).is_some() && !is_only_players(name) {
            self.engine().cvar_set(name, value)?;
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
            self.warn(&format!(
                "^&E0WARNING: Unknown flags passed to registercvar(\"{name}\", \"{value}\", {unknown:x})\n"
            ));
        }
        let refused = name.is_empty() || name.bytes().any(|byte| REFUSED.contains(&byte));
        let asked = Asked {
            saved: flags & ASK_SAVED != 0,
            private: flags & ASK_PRIVATE != 0,
        };
        let maker = Maker::Program(Registered::Asked(asked));
        let made = !refused && self.engine().cvars.make(&name, &value, maker);
        self.return_float(if made { 1.0 } else { 0.0 })
    }
}
